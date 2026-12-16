// Am I Changed? UI. Talks only to the local Rust core through Tauri IPC.
// Every string that comes from the catalog or the hardware goes through esc().

type Level = "green" | "amber" | "red" | "grey";
type Severity = "info" | "ok" | "warning" | "changed" | "tamper";

interface SystemInfo {
  hw_model: string | null; cpu_brand: string | null; mem_bytes: number | null;
  os_version: string | null; os_build: string | null; arch: string | null;
  translated: boolean; board_id: string | null;
}
interface BatteryTelemetry {
  present: boolean; serial: string | null; manufacturer: string | null; device_name: string | null;
  firmware_version: string | null; cycle_count: number | null; design_capacity: number | null;
  max_capacity: number | null; raw_max_capacity: number | null; nominal_charge_capacity: number | null;
  full_charge_capacity: number | null; raw_current_capacity: number | null; current_capacity: number | null;
  manufacture_date_raw: number | null; voltage_mv: number | null; amperage_ma: number | null;
  instant_amperage_ma: number | null; battery_power_mw: number | null; temperature_raw: number | null;
  virtual_temperature_raw: number | null; external_connected: boolean | null; is_charging: boolean | null;
  avg_time_to_empty_min: number | null; avg_time_to_full_min: number | null;
  permanent_failure_status: number | null; total_operating_time_h: number | null;
  qmax: number[]; cell_voltage_mv: number[]; weighted_ra: number[]; smc_temps_c: number[];
  source_class: string | null;
}
interface SmartLog {
  critical_warning: number; temperature_c: number; available_spare_pct: number;
  available_spare_threshold_pct: number; percentage_used: number; data_units_read: number;
  data_units_written: number; power_cycles: number; power_on_hours: number;
  unsafe_shutdowns: number; media_errors: number;
}
interface SsdTelemetry {
  present: boolean; model: string | null; firmware: string | null; controller_class: string | null;
  smart: SmartLog | null; smart_error: string | null;
}
interface BatterySpec {
  battery_part: string | null; apple_service_pn: string | null; design_mah: number | null;
  mah_tolerance: number | null; design_wh: number | null; nominal_v: number | null;
  cells_series: number | null; gauge_ic: string | null; temp_unit: string | null;
}
interface Part {
  category: string; part_name: string; apple_service_pn: string | null; part_code: string | null;
  color_variant: string | null; notes: string | null; source_url: string | null;
}
interface Release {
  marketing_name: string | null; a_numbers: string | null; released: string | null;
  discontinued: string | null; colors: string | null;
}
interface Oem { oem_code: string; oem_name: string; serial_prefix: string; samples: number | null }
interface Model {
  hw_model: string; a_number: string | null; emc_number: string | null; board_id: string | null;
  logic_board_num: string | null; family: string; marketing_name: string; arch: string;
  chip_family: string | null; cpu_options: string | null; gpu_options: string | null;
  ram_specs: string | null; ssd_specs: string | null; display_specs: string | null; ports_io: string | null;
  intro_ym: number | null; disc_ym: number | null; battery: BatterySpec | null;
  parts: Part[]; oems: Oem[]; releases: Release[]; sources: Record<string, string>;
}
interface DecodedDate { year: number; month: number; day: number | null; method: string; note: string }
interface Derived {
  os_health_pct: number | null; raw_health_pct: number | null; temperature_c: number | null;
  temperature_unit: string | null; temperature_unit_calibrated: boolean; power_w: number | null;
  cell_spread_mv: number | null; manufacture_date: DecodedDate | null; age_days: number | null;
  time_to_empty_min: number | null; ssd_hours_per_cycle: number | null;
}
interface Finding { code: string; severity: Severity; text: string }
interface Snapshot {
  taken_at_unix: number; app_version: string; catalog_built_at: string | null;
  system: SystemInfo; battery: BatteryTelemetry; ssd: SsdTelemetry; model: Model | null;
  derived: Derived; verdict: { level: Level; headline: string; findings: Finding[] };
}
interface CatalogRow {
  hw_model: string; marketing_name: string; family: string; arch: string; a_number: string | null;
  emc_number: string | null; chip_family: string | null; intro_ym: number | null; disc_ym: number | null;
  design_wh: number | null; design_mah: number | null; battery_part: string | null; parts_count: number;
}

declare global {
  interface Window { __TAURI__: { core: { invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> } } }
}

const invoke = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> => window.__TAURI__.core.invoke<T>(cmd, args);

// ---------- helpers ----------

const $ = <T extends HTMLElement = HTMLElement>(id: string): T => document.getElementById(id) as T;

function esc(v: unknown): string {
  return String(v ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);
}

const DASH = "—";
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const num = (v: number | null | undefined, digits = 0): string =>
  v == null || !isFinite(v) ? DASH : v.toLocaleString(undefined, { minimumFractionDigits: digits, maximumFractionDigits: digits });
/** Number with unit, or a bare dash when missing. */
const unit = (v: number | null | undefined, u: string, digits = 0): string => (v == null || !isFinite(v) ? DASH : `${num(v, digits)} ${u}`);
const ymText = (ym: number | null): string => {
  if (ym == null) return DASH;
  if (ym === 999912) return "still on sale";
  return `${MONTHS[(ym % 100) - 1] ?? "?"} ${Math.floor(ym / 100)}`;
};

/** Days -> [years, months, days], same split as the Rust decoder. */
function span(days: number): [number, number, number] {
  const y = Math.floor(days / 365);
  const rest = days - y * 365;
  const m = Math.floor(rest / 30.4375);
  return [y, m, rest - Math.floor(m * 30.4375)];
}
const plural = (n: number, w: string) => `${n} ${w}${n === 1 ? "" : "s"}`;
const spanText = (days: number): string => {
  const [y, m, d] = span(days);
  return [y && plural(y, "yr"), m && plural(m, "mo"), (!y || !m) && plural(d, "day")].filter(Boolean).join(", ");
};
const hoursText = (h: number): string => {
  const days = Math.floor(h / 24);
  return days ? `${spanText(days)}, ${plural(Math.round(h - days * 24), "hr")}` : plural(Math.round(h), "hr");
};

function sourceBadge(m: Model | null, field: string): string {
  const s = m?.sources[field];
  return s ? `<span class="badge ${s === "measured" ? "measured" : ""}" title="Source of this value">${esc(s)}</span>` : "";
}

/** Catalog text joins multiple releases with " || " and options with " / ". */
const longText = (v: string | null): string => (v ? esc(v.replace(/ \|\| /g, "\n")) : `<span class="muted">${DASH}</span>`);

function kv(rows: [string, string][]): string {
  return `<dl class="kv">${rows.map(([k, v]) => `<dt>${esc(k)}</dt><dd>${v}</dd>`).join("")}</dl>`;
}

let toastTimer = 0;
function toast(msg: string): void {
  const t = $("toast");
  t.textContent = msg;
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => (t.hidden = true), 4000);
}

// ---------- verdict & pills ----------

const SEV_ICON: Record<Severity, string> = { tamper: "✕", changed: "!", warning: "!", ok: "✓", info: "i" };
let showAllFindings = false;

function renderVerdict(s: Snapshot): void {
  const v = s.verdict;
  $("verdict").className = `verdict ${v.level}`;
  $("verdict-headline").textContent = v.headline;
  $("verdict-sub").textContent = s.model
    ? `${s.model.marketing_name} · ${s.model.hw_model}`
    : `${s.system.hw_model ?? "Unknown Mac"} (not in the catalog)`;
  const important = v.findings.filter((f) => f.severity !== "info");
  const list = showAllFindings || important.length === 0 ? v.findings : important;
  $("verdict-findings").innerHTML = list
    .map((f) => `<li><span class="sev sev-${f.severity}" aria-label="${f.severity}">${SEV_ICON[f.severity]}</span><span>${esc(f.text)}</span></li>`)
    .join("");
  const more = $<HTMLButtonElement>("verdict-more");
  const hiddenCount = v.findings.length - important.length;
  more.hidden = hiddenCount === 0 || important.length === 0;
  more.textContent = showAllFindings ? "Show fewer details" : `Show ${plural(hiddenCount, "more note")}`;
}

function renderPills(s: Snapshot): void {
  const b = s.battery, d = s.derived;
  $("pill-health").textContent = d.raw_health_pct == null ? DASH : `${num(d.raw_health_pct, 1)}%`;
  $("pill-health-sub").textContent =
    b.raw_max_capacity != null && b.design_capacity != null
      ? `${num(b.raw_max_capacity)} of ${num(b.design_capacity)} mAh · macOS ${d.os_health_pct == null ? DASH : num(d.os_health_pct, 0) + "%"}`
      : "";

  $("pill-cycles").textContent = num(b.cycle_count);
  const years = d.age_days != null ? d.age_days / 365.25 : null;
  $("pill-cycles-sub").textContent =
    b.cycle_count != null && years && years > 0.1 ? `≈ ${num(b.cycle_count / years, 0)} per year since made` : "";

  const md = d.manufacture_date;
  if (md) {
    const approx = md.method !== "sbs";
    $("pill-made").textContent = `${approx ? "≈ " : ""}${md.day ? md.day + " " : ""}${MONTHS[md.month - 1]} ${md.year}`;
    $("pill-made-sub").textContent = d.age_days != null ? `${spanText(d.age_days)} old${approx ? " · est. from serial" : ""}` : "";
    $("pill-made-sub").title = md.note;
  } else {
    $("pill-made").textContent = DASH;
    $("pill-made-sub").textContent = "date not readable";
  }

  const w = d.power_w;
  $("pill-power").textContent = w == null ? DASH : `${num(Math.abs(w), 1)} W`;
  const flow = w == null ? "" : b.is_charging ? "charging" : w < -0.5 ? "on battery" : b.external_connected ? "on adapter" : "idle";
  const t = d.temperature_c;
  $("pill-power-sub").textContent = [flow, t == null ? "" : `${num(t, 1)} °C / ${num(t * 9 / 5 + 32, 0)} °F`].filter(Boolean).join(" · ");
}

// ---------- tabs ----------

function renderOverview(s: Snapshot): void {
  const m = s.model, sys = s.system;
  const boardIds = (m?.board_id ?? "").split(/,\s*/).filter(Boolean);
  const boardStatus = !sys.board_id
    ? `<span class="muted">not exposed by this Mac</span>`
    : boardIds.length === 0
      ? `<span class="muted">no reference</span>`
      : boardIds.includes(sys.board_id)
        ? `<span class="ok">✓ matches</span>`
        : `<span class="bad">✕ differs</span>`;
  const gb = sys.mem_bytes ? `${num(sys.mem_bytes / 2 ** 30)} GB` : DASH;
  const row = (label: string, detected: string, catalog: string, field?: string) =>
    `<tr><th scope="row">${esc(label)}</th><td>${detected}</td><td class="long">${catalog}${field ? sourceBadge(m, field) : ""}</td></tr>`;
  const notReadable = `<span class="muted">not readable by software — printed on the bottom case</span>`;

  const releases = m?.releases.length
    ? `<h2>Releases sharing ${esc(m.hw_model)}</h2><table><thead><tr><th>Name</th><th>A-number</th><th>Released</th><th>Discontinued</th><th>Colours</th></tr></thead><tbody>${m.releases
        .map((r) => `<tr><td>${esc(r.marketing_name)}</td><td class="mono">${esc(r.a_numbers)}</td><td>${esc(r.released ?? DASH)}</td><td>${esc(r.discontinued ?? DASH)}</td><td>${esc(r.colors ?? DASH)}</td></tr>`)
        .join("")}</tbody></table>`
    : "";

  $("panel-overview").innerHTML = `
    <table class="match">
      <thead><tr><th>Field</th><th>This Mac</th><th>Catalog</th></tr></thead>
      <tbody>
        ${row("Model identifier", `<span class="mono">${esc(sys.hw_model ?? DASH)}</span>`, m ? `<span class="ok">✓ ${esc(m.hw_model)}</span>` : `<span class="warn">not in catalog</span>`)}
        ${row("Name", "", m ? esc(m.marketing_name) : DASH, "models.marketing_name")}
        ${row("Board ID", `<span class="mono">${esc(sys.board_id ?? DASH)}</span> ${boardStatus}`, `<span class="mono">${esc(m?.board_id ?? DASH)}</span>`, "models.board_id")}
        ${row("A-number", notReadable, `<span class="mono">${esc(m?.a_number ?? DASH)}</span>`, "models.a_number")}
        ${row("EMC", notReadable, `<span class="mono">${esc(m?.emc_number ?? DASH)}</span>`, "models.emc_number")}
        ${row("Logic board", `<span class="muted">${DASH}</span>`, `<span class="mono">${esc(m?.logic_board_num ?? DASH)}</span>`, "models.logic_board_num")}
        ${row("Processor", esc(sys.cpu_brand ?? DASH), longText(m?.cpu_options ?? m?.chip_family ?? null), "models.cpu_options")}
        ${row("Graphics", "", longText(m?.gpu_options ?? null), "models.gpu_options")}
        ${row("Memory", esc(gb), longText(m?.ram_specs ?? null), "models.ram_specs")}
        ${row("Storage", esc(s.ssd.model ?? DASH), longText(m?.ssd_specs ?? null), "models.ssd_specs")}
        ${row("Display", "", longText(m?.display_specs ?? null), "models.display_specs")}
        ${row("Ports", "", longText(m?.ports_io ?? null), "models.ports_io")}
        ${row("Sold", "", m ? `${esc(ymText(m.intro_ym))} – ${esc(ymText(m.disc_ym))}` : DASH, "models.disc_ym")}
        ${row("macOS", esc(`${sys.os_version ?? DASH} (${sys.os_build ?? DASH})`), "")}
        ${row("Architecture", esc(`${sys.arch ?? DASH}${sys.translated ? " (this app is running under Rosetta)" : ""}`), esc(m?.arch ?? DASH), "models.arch")}
      </tbody>
    </table>
    <p class="note">Badges show where each catalog value came from; “measured” means read from a real Mac’s battery.</p>
    ${releases}`;
}

function bars(values: number[], label: (i: number) => string, pct: (v: number) => number, text: (v: number) => string, warn: (v: number) => boolean): string {
  return `<div class="bars">${values
    .map((v, i) => `<div class="bar-row"><span>${esc(label(i))}</span><div class="bar-track" role="img" aria-label="${esc(label(i))}: ${esc(text(v))}"><div class="bar-fill ${warn(v) ? "warn" : ""}" style="width:${Math.max(2, Math.min(100, pct(v))).toFixed(1)}%"></div></div><span class="num">${esc(text(v))}</span></div>`)
    .join("")}</div>`;
}

function renderCells(s: Snapshot): void {
  const b = s.battery, d = s.derived, spec = s.model?.battery ?? null;
  if (!b.source_class) {
    $("panel-cells").innerHTML = `<p class="empty">No internal battery found.</p>`;
    return;
  }
  const spread = d.cell_spread_mv;
  const cells = b.cell_voltage_mv.length
    ? bars(b.cell_voltage_mv, (i) => `Cell ${i + 1}`, (v) => ((v - 3000) / 1400) * 100, (v) => `${num(v)} mV`, () => (spread ?? 0) > 40) +
      `<p class="note">Spread ${num(spread)} mV ${spread != null && spread > 40 ? `<span class="warn">— over the 40 mV balance limit</span>` : `<span class="ok">— balanced</span>`}. Bars span 3.0–4.4 V.</p>`
    : `<p class="muted">This gauge doesn't publish per-cell voltages.</p>`;
  const design = b.design_capacity ?? 0;
  const qmax = b.qmax.length
    ? bars(b.qmax, (i) => `Bank ${i + 1}`, (v) => (design ? (v / design) * 100 : 0), (v) => `${num(v)} mAh`, (v) => design > 0 && v / design < 0.8) +
      `<p class="note">Qmax is each cell bank's measured chemical capacity; bars are relative to the ${num(design)} mAh design capacity.</p>`
    : `<p class="muted">This gauge doesn't publish Qmax.</p>`;
  const ra = b.weighted_ra.length ? esc(b.weighted_ra.join(", ")) : `<span class="muted">not published by this gauge</span>`;
  const temp = d.temperature_c == null
    ? DASH
    : `${num(d.temperature_c, 1)} °C <span class="muted">(raw ${esc(b.temperature_raw)}, read as ${esc(d.temperature_unit)}${d.temperature_unit_calibrated ? ", unit matched to the SMC sensors" : ", unit assumed"})</span>`;
  const tte = d.time_to_empty_min == null ? (b.external_connected ? "hidden while on power" : DASH) : `${num(d.time_to_empty_min)} min`;

  $("panel-cells").innerHTML = `
    <div class="cols">
      <div><h2>Cell voltages</h2>${cells}</div>
      <div><h2>Qmax per bank</h2>${qmax}</div>
    </div>
    <div class="cols">
      <div>
        <h2>Health</h2>
        ${kv([
          ["macOS health", d.os_health_pct == null ? DASH : `${num(d.os_health_pct, 1)}%`],
          ["Raw chemical health", d.raw_health_pct == null ? DASH : `${num(d.raw_health_pct, 1)}%`],
          ["Design capacity", `${unit(b.design_capacity, "mAh")}${spec?.design_mah ? ` <span class="muted">(reference ${num(spec.design_mah)}${sourceBadge(s.model, "batteries.design_mah")})</span>` : ""}`],
          ["Raw max capacity", unit(b.raw_max_capacity, "mAh")],
          ["Nominal charge capacity", unit(b.nominal_charge_capacity, "mAh")],
          ["Full charge capacity", unit(b.full_charge_capacity, "mAh")],
          ["Cycle count", num(b.cycle_count)],
          ["Gauge operating time", b.total_operating_time_h == null ? DASH : `${num(b.total_operating_time_h)} h <span class="muted">(${esc(hoursText(b.total_operating_time_h))})</span>`],
          ["Weighted Ra", ra],
          ["Permanent failure flag", b.permanent_failure_status == null ? DASH : b.permanent_failure_status === 0 ? `<span class="ok">none</span>` : `<span class="bad">0x${b.permanent_failure_status.toString(16)}</span>`],
        ])}
      </div>
      <div>
        <h2>Pack identity &amp; live readings</h2>
        ${kv([
          ["Manufacturer", esc(b.manufacturer ?? DASH)],
          ["Serial", `<span class="mono">${esc(b.serial ?? DASH)}</span>`],
          ["Gauge chip", `${esc(b.device_name ?? DASH)}${spec?.gauge_ic ? ` <span class="muted">(reference ${esc(spec.gauge_ic)}${sourceBadge(s.model, "batteries.gauge_ic")})</span>` : ""}`],
          ["Gauge firmware", esc(b.firmware_version ?? DASH)],
          ["Apple battery part", `${esc(spec?.battery_part ?? DASH)}${spec?.apple_service_pn ? ` · <span class="mono">${esc(spec.apple_service_pn)}</span>` : ""}`],
          ["Voltage", unit(b.voltage_mv, "mV")],
          ["Current", unit(b.instant_amperage_ma ?? b.amperage_ma, "mA")],
          ["Temperature", temp],
          ["SMC battery sensors", b.smc_temps_c.length ? esc(b.smc_temps_c.map((t) => t.toFixed(1)).join(", ")) + " °C" : `<span class="muted">unavailable</span>`],
          ["Time to empty", tte],
          ["Power source", b.external_connected ? (b.is_charging ? "adapter, charging" : "adapter, not charging") : "battery"],
        ])}
      </div>
    </div>`;
}

function renderSsd(s: Snapshot): void {
  const ssd = s.ssd, sm = ssd.smart;
  const head = kv([
    ["Model", esc(ssd.model ?? DASH)],
    ["Firmware", esc(ssd.firmware ?? DASH)],
    ["Controller", `<span class="mono">${esc(ssd.controller_class ?? DASH)}</span>`],
  ]);
  if (!sm) {
    $("panel-ssd").innerHTML = `<h2>Drive</h2>${head}<p class="note warn">SMART data unavailable: ${esc(ssd.smart_error ?? "unknown reason")}</p>`;
    return;
  }
  const tb = (units: number) => (units * 512000) / 1e12;
  const ratio = s.derived.ssd_hours_per_cycle;
  $("panel-ssd").innerHTML = `
    <div class="cols">
      <div><h2>Drive</h2>${head}</div>
      <div>
        <h2>Wear</h2>
        ${bars([sm.percentage_used], () => "Used", (v) => v, (v) => `${v}%`, (v) => v >= 80)}
        ${bars([sm.available_spare_pct], () => "Spare", (v) => v, (v) => `${v}%`, (v) => v <= sm.available_spare_threshold_pct)}
      </div>
    </div>
    <h2>SMART counters</h2>
    ${kv([
      ["Power-on hours", `${num(sm.power_on_hours)} h <span class="muted">(${esc(hoursText(sm.power_on_hours))})</span>`],
      ["Data written", `${num(tb(sm.data_units_written), 2)} TB`],
      ["Data read", `${num(tb(sm.data_units_read), 2)} TB`],
      ["Power cycles", num(sm.power_cycles)],
      ["Unsafe shutdowns", num(sm.unsafe_shutdowns)],
      ["Media errors", sm.media_errors ? `<span class="bad">${num(sm.media_errors)}</span>` : `<span class="ok">0</span>`],
      ["Critical warning", sm.critical_warning ? `<span class="bad">0x${sm.critical_warning.toString(16)}</span>` : `<span class="ok">none</span>`],
      ["Drive temperature", `${num(sm.temperature_c)} °C`],
      ["SSD hours per battery cycle", ratio == null ? DASH : num(ratio, 1)],
    ])}
    <p class="note">Apple SSDs count only active hours, so power-on hours run well below the Mac's real age. That is why SSD-hour checks in the verdict only ever warn.</p>`;
}

// ---------- parts ----------

const CORE_ORDER = [
  "Battery", "Display Assembly", "Logic Board", "Top Case / Keyboard", "Trackpad", "Trackpad Flex Cable",
  "Touch ID Sensor", "Speakers", "Cooling Fans", "USB-C / MagSafe I/O Board", "Bottom Case",
];
let partsModel: Model | null = null;

const partSource = (url: string | null): string =>
  !url ? "" : url.includes("apple.com") ? "Apple manual" : url.includes("ifixit.com") ? "iFixit" : "other";

function renderParts(): void {
  const body = $("parts-body");
  const m = partsModel;
  if (!m) {
    body.innerHTML = `<p class="empty">Pick a model.</p>`;
    return;
  }
  const q = $<HTMLInputElement>("parts-filter").value.trim().toLowerCase();
  const appleOnly = $<HTMLInputElement>("parts-apple-only").checked;
  const parts = m.parts.filter(
    (p) =>
      (!appleOnly || p.apple_service_pn) &&
      (!q || [p.category, p.part_name, p.apple_service_pn, p.part_code, p.color_variant, p.notes].join(" ").toLowerCase().includes(q)),
  );
  const groups = new Map<string, Part[]>();
  for (const p of parts) groups.set(p.category, [...(groups.get(p.category) ?? []), p]);
  const order = [...groups.keys()].sort((a, b) => {
    const ia = CORE_ORDER.indexOf(a), ib = CORE_ORDER.indexOf(b);
    return (ia < 0 ? 99 : ia) - (ib < 0 ? 99 : ib) || a.localeCompare(b);
  });
  const spec = m.battery;
  const batteryCard = spec
    ? `<h2>Battery reference</h2>${kv([
        ["Battery part", esc(spec.battery_part ?? DASH) + sourceBadge(m, "batteries.battery_part")],
        ["Apple service PN", `<span class="mono">${esc(spec.apple_service_pn ?? DASH)}</span>`],
        ["Design capacity", unit(spec.design_mah, "mAh") + sourceBadge(m, "batteries.design_mah")],
        ["Energy", unit(spec.design_wh, "Wh", 1) + sourceBadge(m, "batteries.design_wh")],
        ["Nominal voltage", unit(spec.nominal_v, "V", 2) + sourceBadge(m, "batteries.nominal_v")],
        ["Cells in series", num(spec.cells_series)],
        ["Known OEM serial prefixes", m.oems.length ? esc(m.oems.map((o) => `${o.oem_code} ${o.serial_prefix} (${o.samples ?? 1} measured)`).join(", ")) : `<span class="muted">none measured yet</span>`],
      ])}`
    : "";
  body.innerHTML = `${batteryCard}
    <p class="note">${parts.length} of ${m.parts.length} parts for ${esc(m.marketing_name)}.</p>
    ${order
      .map(
        (cat) => `<h2>${esc(cat)}</h2><table><thead><tr><th>Part</th><th>Apple PN</th><th>Code</th><th>Colour</th><th>Source</th></tr></thead><tbody>${groups
          .get(cat)!
          .map(
            (p) => `<tr><td>${esc(p.part_name)}${p.notes ? `<div class="note">${esc(p.notes)}</div>` : ""}</td><td class="mono">${esc(p.apple_service_pn ?? "")}</td><td class="mono">${esc(p.part_code ?? "")}</td><td>${esc(p.color_variant ?? "")}</td><td title="${esc(p.source_url ?? "")}">${esc(partSource(p.source_url))}</td></tr>`,
          )
          .join("")}</tbody></table>`,
      )
      .join("") || `<p class="empty">No parts match.</p>`}`;
}

async function selectPartsModel(hw: string): Promise<void> {
  $<HTMLSelectElement>("parts-model").value = hw;
  partsModel = await invoke<Model | null>("get_model", { hwModel: hw });
  renderParts();
}

// ---------- catalog ----------

let allRows: CatalogRow[] = [];

async function renderCatalog(query: string): Promise<void> {
  const rows = await invoke<CatalogRow[]>("catalog_rows", { query });
  $("catalog-count").textContent = `${rows.length} of ${allRows.length} models`;
  $("catalog-body").innerHTML = rows.length
    ? `<table><thead><tr><th>Model</th><th>Identifier</th><th>A-number</th><th>EMC</th><th>Chip</th><th>Sold</th><th class="num">Battery</th></tr></thead><tbody>${rows
        .map(
          (r) => `<tr class="clickable" data-hw="${esc(r.hw_model)}" tabindex="0"><td>${esc(r.marketing_name)}</td><td class="mono">${esc(r.hw_model)}</td><td class="mono">${esc(r.a_number ?? "")}</td><td class="mono">${esc(r.emc_number ?? "")}</td><td>${esc(r.chip_family ?? "")}</td><td>${esc(ymText(r.intro_ym))} – ${esc(ymText(r.disc_ym))}</td><td class="num">${r.design_wh ? esc(num(r.design_wh, 1)) + " Wh" : ""}${r.battery_part ? `<div class="note">${esc(r.battery_part)}</div>` : ""}</td></tr>`,
        )
        .join("")}</tbody></table><p class="note">Select a model to open its parts list.</p>`
    : `<p class="empty">No models match.</p>`;
}

// ---------- wiring ----------

let current: Snapshot | null = null;

function selectTab(id: string): void {
  for (const t of document.querySelectorAll<HTMLButtonElement>('[role="tab"]')) {
    const on = t.id === id;
    t.setAttribute("aria-selected", String(on));
    t.tabIndex = on ? 0 : -1;
    $(t.getAttribute("aria-controls")!).hidden = !on;
  }
}

async function refresh(): Promise<void> {
  const btn = $<HTMLButtonElement>("act-refresh");
  btn.disabled = true;
  try {
    const s = await invoke<Snapshot>("get_snapshot");
    current = s;
    renderVerdict(s);
    renderPills(s);
    renderOverview(s);
    renderCells(s);
    renderSsd(s);
    $("footer").textContent =
      `Read ${new Date(s.taken_at_unix * 1000).toLocaleString()} · app ${s.app_version} · catalog built ${s.catalog_built_at?.slice(0, 10) ?? "?"} · fully offline: this app never uses the network`;
  } catch (e) {
    $("verdict-headline").textContent = "Couldn't read this Mac";
    $("verdict-sub").textContent = String(e);
  } finally {
    btn.disabled = false;
  }
}

async function copySummary(): Promise<void> {
  const text = await invoke<string>("diagnostic_summary");
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    // Fallback for webviews without async clipboard access.
    const ta = document.createElement("textarea");
    ta.value = text;
    document.body.append(ta);
    ta.select();
    document.execCommand("copy");
    ta.remove();
  }
  toast("Diagnostic summary copied.");
}

async function init(): Promise<void> {
  const tabs = [...document.querySelectorAll<HTMLButtonElement>('[role="tab"]')];
  for (const t of tabs) {
    t.addEventListener("click", () => selectTab(t.id));
    t.addEventListener("keydown", (e) => {
      const i = tabs.indexOf(t);
      const next = e.key === "ArrowRight" ? tabs[(i + 1) % tabs.length] : e.key === "ArrowLeft" ? tabs[(i - 1 + tabs.length) % tabs.length] : null;
      if (next) {
        selectTab(next.id);
        next.focus();
      }
    });
  }
  $("verdict-more").addEventListener("click", () => {
    showAllFindings = !showAllFindings;
    if (current) renderVerdict(current);
  });
  $("act-refresh").addEventListener("click", refresh);
  $("act-copy").addEventListener("click", () => copySummary().catch((e) => toast(`Copy failed: ${e}`)));
  $("act-export").addEventListener("click", () =>
    invoke<string>("export_snapshot").then((p) => toast(`Saved ${p}`)).catch((e) => toast(`Export failed: ${e}`)),
  );
  $("act-print").addEventListener("click", () => invoke("print_report").catch(() => window.print()));

  $("parts-model").addEventListener("change", (e) => selectPartsModel((e.target as HTMLSelectElement).value));
  $("parts-filter").addEventListener("input", renderParts);
  $("parts-apple-only").addEventListener("change", renderParts);

  let searchTimer = 0;
  $("catalog-search").addEventListener("input", (e) => {
    clearTimeout(searchTimer);
    const q = (e.target as HTMLInputElement).value;
    searchTimer = window.setTimeout(() => renderCatalog(q), 120);
  });
  const openRow = (target: EventTarget | null) => {
    const hw = (target as HTMLElement | null)?.closest<HTMLElement>("tr[data-hw]")?.dataset.hw;
    if (hw) {
      selectTab("tab-parts");
      selectPartsModel(hw);
    }
  };
  $("catalog-body").addEventListener("click", (e) => openRow(e.target));
  $("catalog-body").addEventListener("keydown", (e) => {
    if (e.key === "Enter") openRow(e.target);
  });

  await refresh();
  allRows = await invoke<CatalogRow[]>("catalog_rows", { query: "" });
  $("parts-model").innerHTML = allRows
    .map((r) => `<option value="${esc(r.hw_model)}">${esc(r.marketing_name)} (${esc(r.hw_model)})</option>`)
    .join("");
  await selectPartsModel(current?.model?.hw_model ?? allRows[0]?.hw_model ?? "");
  await renderCatalog("");
}

init();

export {};
