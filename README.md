# Am I Changed? suite

Two parts:

- **`pipeline/`**: builds an evidence-backed MacBook hardware, parts and battery database (`pipeline/dist/mac_hardware.db` + `.json`).
- **`app/`**: an offline macOS app that embeds that JSON and checks whether a Mac's battery is original. Rust readers, verdict engine, UI and universal DMG packaging are built.

## Pipeline

```bash
cd pipeline
python3 -m venv .venv && .venv/bin/pip install -r requirements.txt
python3 scrapers/00_fetch_apple_specs.py        # Apple identify + Tech Specs pages (highest authority)
python3 scrapers/00b_fetch_apple_repair_manuals.py  # Apple Self Service Repair manuals: official part numbers
python3 scrapers/01_parse_opencore.py           # OpenCore macserial: Intel serial model codes
python3 scrapers/02_parse_appledb_mactracker.py # AppleDB releases (+ Mactracker inventory if installed)
python3 scrapers/03_fetch_ifixit_parts.py       # iFixit parts, Apple PNs, battery mAh/Wh/V (~20 min first run)
python3 scrapers/04_scrape_everymac_probes.py   # hand-saved EveryMac pages + real-Mac battery probes
python3 scrapers/05_build_db.py                 # merge -> dist/ and app/src-tauri/data/
.venv/bin/python -m pytest -q tests
```

Scrapers 00–04 write parsed results to `data/scraped/*.json`, and those files are committed. That means `05_build_db.py` and the tests run fully offline. Raw HTTP responses are cached in `raw_cache/`, which is gitignored because it's large. Requests are throttled to one every 1.5 s, retried, and cached.

### How the data stays honest

- **Every value records its source.** The `provenance` table keeps every candidate value from every source, and the value used is marked `chosen=1`.
  - The source priority is `manual > measured > apple > appledb > ifixit > opencore > everymac > derived > assumption`.
- **Disagreements stay visible.** When sources disagree, the `conflicts` view lists every candidate. Nothing is dropped silently.
- **Nothing is guessed.** If no source states a value, the column is `NULL`. For that reason `batteries.design_mah` is nullable, unlike in the original spec.
- **Derived and assumed values are labelled.** Examples are `cells_series` (calculated from voltage) and `temp_unit` (a rule based on architecture, not yet verified).
- **Models are matched on `hw.model`, never on A-number.** A2338 covers both the M1 and M2 13-inch Pro.
- **Releases are kept separate.** One `hw.model` can cover several releases (MacBookPro15,1 is both the 2018 and 2019 15-inch), and the `releases` table keeps them apart.
- **Bad battery listings are rejected, with the reason recorded.** An iFixit battery listing is not used for a model if:
  - its Wh differs from Apple's spec for that model by more than 3% (another generation's pack, or a differently rated replacement), or
  - its own mAh × V contradicts its own Wh by more than 3%.

  The listing still appears under parts, and the reason is stored in `provenance` (fields ending `_rejected`).
- **iFixit mAh figures are retail-label values, not the battery's own reading.** Only `measured` values (from `tools/collect_this_mac.py`) come straight from a battery's BMS.
- **`seed_macs.json` holds only hand-curated facts.** Every override must cite a `ref`, and the build fails without one.

Useful queries:

```bash
sqlite3 pipeline/dist/mac_hardware.db "SELECT * FROM conflicts"
sqlite3 pipeline/dist/mac_hardware.db "SELECT field, value, source, ref, chosen FROM provenance WHERE key='MacBookPro15,1'"
```

### Sources: what works and what doesn't (checked Dec 2026)

| Source | Status | Gives |
|---|---|---|
| support.apple.com identify + Tech Specs | ✅ scraped | names, `hw.model`, colors, order numbers, CPU/GPU/RAM/SSD/display/ports, battery Wh |
| support.apple.com Self Service Repair manuals | ✅ scraped (HTML, no PDFs needed) | official orderable parts + 661-/923- PNs, per color and logic-board config (2020+ models, 28 manuals) |
| api.appledb.dev | ✅ scraped | A-numbers, board IDs, SoC, arch, release/discontinue dates (incl. 2026 MacBook Neo, M5, M6) |
| OpenCorePkg macserial | ✅ scraped | Intel only: serial model codes, reference CPU |
| iFixit `/Parts/` pages | ✅ scraped (REST API returns 401) | parts per `hw.model`, Apple 661-/923- PNs, EMC numbers, battery mAh/Wh/V |
| EveryMac | ❌ 403 to scripts | parses pages you save by hand (optional) |
| linux-hardware.org | ❌ no Apple battery data | replaced by real-Mac probes (below) |
| Mactracker.app | ❌ not used | its catalog is encrypted; decrypting it would bypass the developer's protection |

## App (`app/src-tauri/`)

```bash
cd app && npm install && npm run build                 # UI: src/*.ts -> dist/ (TypeScript is the only npm dependency)
cd src-tauri
cargo test                                            # 31 tests, incl. live reads on this Mac
cargo run                                             # the app window (debug builds log each IPC call)
cargo run -- --print-summary                          # headless: readers + verdict as text
cargo run -- --print-json                             # headless: full snapshot JSON
```

Pinned to Rust 1.88 (`rust-version` in Cargo.toml; the lockfile was resolved with
`CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=fallback`), which gives Tauri 2.11.

What the readers do (all in-process, no subprocesses, no network):

| Data | How |
|---|---|
| hw.model, CPU, RAM, macOS | `sysctlbyname` |
| Battery | `AppleSmartBattery` (+ `AppleSmartBatteryPack`) registry properties, incl. `BatteryData` and `LifetimeData` |
| NVMe SMART | **Not** a registry property: loaded through the system `NVMeSMARTLib.plugin` (`IOCreatePlugInInterfaceForService`). The user client is exclusive, so reads are serialised and retried. |
| Battery temperature | SMC thermistors `TB0T`–`TB3T` (typed `sp78`/`flt`), used to pick the unit of the gauge's own `Temperature` |

Things measured on this Mac (MacBookPro15,1, Intel) that differ from the original spec:
- **Temperature unit:** Apple documents none for the registry key. On Intel, deciK matched the SMC sensors to 0.1 °C; centi-°C was ~2 °C off. The spec's "centiK" for Apple silicon would give about −240 °C, so it is read as centi-°C, and the SMC decides whenever it is readable.
- **ManufactureDate** on this Intel gauge is ASCII packed into an integer ("924023"), not an SBS word. The date falls back to the pack serial's year/week digits, labelled as an estimate.
- **SSD power-on hours undercount** on Apple SSDs (2,919 h here vs 46,027 h of gauge operating time), so SSD-hours rules only warn, never decide.

Verdict rules that the spec made decisive but that have innocent explanations are warnings, not "TAMPERED":
- SSD hours vs low cycles: a Mac that lives on the charger.
- Identical Qmax before about 50 cycles: the gauge hasn't learned yet.
- Cycle reset: red only when SSD hours corroborate it.

"Original" is only claimed when the maker is a known Apple supplier and the pack date falls inside the model's production window. Otherwise the verdict is "UNDETERMINED".

Sandbox: `Entitlements.plist` turns the App Sandbox on. It also grants `network.client`, only because WebKit on macOS 26 will not start without it (the window stays blank); the app has no network client code, the page's CSP allows only the app's own files, and there is no `network.server`. Tested on a signed build: SMART needs the `AppleNVMeSMARTUserClient` exception and SMC needs `AppleSMCClient`. Without them both reads come back empty.

### Test this Mac

A tab of hardware tests. Each runs only when started; results stay in memory and go into Copy Summary, Export JSON (`mac_tests`) and Print.

| Test | How | Judged by |
|---|---|---|
| Specs vs database | CPU cores (sysctl), memory, internal SSD size (IOMedia), native screen resolution (CoreGraphics), GPU cores (AGXAccelerator) against the numbers in Apple's spec text for this model | the app: fails on a value Apple never sold for the model |
| CPU stress | every logical core runs a fixed integer/float work unit; each answer is checked against one worked out first; per-second scores, CPU temperature and fans from the SMC (`stress.rs`) | the app: any wrong answer or stalled thread fails; >40% slowdown or ≥100 °C warns |
| GPU stress | WebGL 2 integer shader over 1024² pixels for 30 s, spot-checked against the same maths on the CPU. Low-power GPU only: on dual-GPU Macs the discrete AMD GPU is never woken (and `NSSupportsAutomaticGraphicsSwitching` keeps the whole app off it), since a failing one can crash the Mac | the app |
| Screen, speakers, microphone, camera | full-screen colours; left/right tones and a sweep; 3 s recording played back; live preview | the person, with Pass/Fail buttons |
| Keyboard, trackpad | every key by its physical code; whole-surface coverage, click, right-click, scroll, Force Click | the app |
| Touch ID | LocalAuthentication finger test. Without an enrolled fingerprint the sensor is reported as not confirmed, because macOS gives the same answer on a VM with no sensor | the app (needs a fingerprint set up) |

Scores are the app's own points (`BENCH_VERSION`), not Geekbench, and there are no reference runs per model yet, so they compare Macs tested with this app rather than rank one against its model. Camera and microphone need `device.camera` / `device.audio-input` entitlements and the usage strings in `src-tauri/Info.plist`; macOS still asks the user first.

## Releases

`.github/workflows/release.yml` runs every test on each push and pull request (macOS runner; tests that read real battery/SSD/SMC hardware skip themselves on CI VMs). Pushing a version tag also builds and publishes a release:

```bash
git tag v0.2.0
git push origin v0.2.0
```

The release job:
1. Sets the app version from the tag (`v0.2.0` → `0.2.0`).
2. Runs `app/scripts/package_universal_dmg.sh`, which builds one universal (arm64 + x86_64) app and an ad-hoc signed DMG, then fails unless:
   - the binary holds both architectures,
   - it links only Apple system libraries,
   - the signature verifies,
   - the sandbox is on and there is no `network.server` entitlement,
   - no network client crate (reqwest, hyper, rustls, …) is compiled in.

   Before that, a smoke job opens the real sandboxed app on an Apple Silicon runner and fails unless its window loads; it keeps a screenshot and the WebKit/sandbox log as a build artifact.
3. Publishes a GitHub release with the DMG, its SHA-256, and notes from `app/scripts/release_notes.sh`: every commit since the previous tag with its full message, plus install steps. Tags with a suffix such as `v0.2.0-beta.1` become pre-releases.

Build the same DMG locally with `app/scripts/package_universal_dmg.sh` (output in `app/release/`). The app is not notarized, since that needs a paid Apple Developer account. Users approve the first launch under System Settings → Privacy & Security.

## Manual data tasks (things only you can do)

In order of value:

1. **Collect battery readings from every MacBook you legitimately have access to.** This is the only source of *measured* design capacity, fuel-gauge chip, cell maker + serial prefix, and the real formats of `ManufactureDate` and `Temperature`. Apple Silicon Macs are the biggest gap.
   ```bash
   python3 pipeline/tools/collect_this_mac.py --history original   # or apple | third-party | unknown
   ```
   It writes `pipeline/contrib/<model>_<id>.json`. The battery serial is cut to its 3-character OEM prefix, and the Mac's own serial is never read. Use `--history original` only when you *know* the battery was never replaced: that is what marks a maker/prefix pair as verified genuine.
2. *(Optional, low value)* **EveryMac**: save model spec pages (File › Save As › Page Source) into `pipeline/data/manual/everymac/`. AppleDB and iFixit already cover most of what it would add.
3. **Review `SELECT * FROM conflicts`.** Where you can prove which value is right, add a `seed_macs.json` override that cites your reference.
