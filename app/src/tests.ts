// "Test this Mac": specs vs the catalog, CPU/GPU stress, and guided checks of the screen,
// keyboard, trackpad, speakers, microphone, camera and Touch ID. Nothing is recorded to
// disk; results live in memory until Copy Summary / Export JSON / Print.

import { $, DASH, esc, invoke, num, toast } from "./util.js";

type Status = "pass" | "fail" | "warn" | "info";
interface Result { status: Status; detail: string }

const NAMES: Record<string, string> = {
  specs: "Specs vs database", cpu: "CPU stress", gpu: "GPU stress", screen: "Screen", keyboard: "Keyboard",
  trackpad: "Trackpad", speakers: "Speakers", mic: "Microphone", camera: "Camera", touchid: "Touch ID",
};
const results = new Map<string, Result>();

function setResult(id: string, status: Status, detail: string): void {
  results.set(id, { status, detail });
  renderResults();
}

const STATUS_TEXT: Record<Status, string> = { pass: "Pass", fail: "Fail", warn: "Check", info: "Info" };
const STATUS_CLASS: Record<Status, string> = { pass: "ok", fail: "bad", warn: "warn", info: "muted" };

function renderResults(): void {
  $("test-results").innerHTML = `<thead><tr><th>Test</th><th>Result</th><th>Details</th></tr></thead><tbody>${Object.entries(NAMES)
    .map(([id, name]) => {
      const r = results.get(id);
      return `<tr><td><a href="#t-${id}" class="jump">${esc(name)}</a></td><td class="${r ? STATUS_CLASS[r.status] : "muted"}"><b>${r ? STATUS_TEXT[r.status] : "Not run"}</b></td><td>${esc(r?.detail ?? "")}</td></tr>`;
    })
    .join("")}</tbody>`;
}

/** Plain-text block appended to Copy Summary. */
export function testsText(): string {
  if (!results.size) return "";
  const lines = [...results].map(([id, r]) => `- ${NAMES[id]}: ${STATUS_TEXT[r.status].toUpperCase()} — ${r.detail}`);
  return `\n\nMac tests\n${lines.join("\n")}`;
}

/** Added to Export JSON as "mac_tests". */
export function testsJson(): Record<string, Result> | null {
  return results.size ? Object.fromEntries(results) : null;
}

/** Two buttons for tests only a person can judge. */
function askUser(id: string, el: HTMLElement, question: string, yes: string, no: string, onDone?: () => void): void {
  el.innerHTML = `<p>${esc(question)}</p><button class="pass">${esc(yes)}</button> <button class="fail">${esc(no)}</button>`;
  el.querySelector<HTMLButtonElement>(".pass")!.onclick = () => {
    setResult(id, "pass", yes);
    el.innerHTML = `<p class="ok">Marked as passed.</p>`;
    onDone?.();
  };
  el.querySelector<HTMLButtonElement>(".fail")!.onclick = () => {
    setResult(id, "fail", no);
    el.innerHTML = `<p class="bad">Marked as failed.</p>`;
    onDone?.();
  };
}

// ---------- specs vs database ----------

interface SpecCheck { item: string; this_mac: string; catalog: string; status: "match" | "mismatch" | "unknown" }
interface Gpu { name: string | null; cores: number | null }
interface Cooling { fans_rpm: number[]; cpu_temp_c: number | null }
interface TouchId { status: string; detail: string }
interface MachineReport {
  facts: { gpus: Gpu[]; wifi: boolean; bluetooth: boolean; logical_cores: number | null };
  checks: SpecCheck[];
  touch_id: TouchId;
  cooling: Cooling;
}

const fans = (rpm: number[]) => (rpm.length ? rpm.map((r) => `${num(r)} rpm`).join(", ") : "no fans (or not readable)");

async function runSpecs(): Promise<void> {
  const body = $("specs-body");
  let r: MachineReport;
  try {
    r = await invoke<MachineReport>("machine_check");
  } catch (e) {
    body.textContent = `Couldn't read the hardware: ${e}`;
    return;
  }
  // Listing devices needs no permission; only names are hidden until access is granted.
  const devices = await navigator.mediaDevices?.enumerateDevices().catch(() => []) ?? [];
  const has = (kind: MediaDeviceKind) => devices.some((d) => d.kind === kind);
  const mark = { match: `<span class="ok">✓ matches</span>`, mismatch: `<span class="bad">✗ not a configuration Apple sold</span>`, unknown: `<span class="muted">can't compare</span>` };
  const present = (b: boolean) => (b ? `<span class="ok">found</span>` : `<span class="warn">not found</span>`);
  body.innerHTML = `<table class="match"><thead><tr><th>Part</th><th>This Mac</th><th>Apple's configurations</th><th></th></tr></thead><tbody>${r.checks
    .map((c) => `<tr><td><b>${esc(c.item)}</b></td><td>${esc(c.this_mac)}</td><td>${esc(c.catalog)}</td><td>${mark[c.status]}</td></tr>`)
    .join("")}</tbody></table>
    <dl class="kv" style="margin-top:12px">
      <dt>Graphics</dt><dd>${esc(r.facts.gpus.map((g) => g.name + (g.cores ? ` (${g.cores}-core)` : "")).join(", ") || DASH)}</dd>
      <dt>Wi-Fi</dt><dd>${present(r.facts.wifi)}</dd>
      <dt>Bluetooth</dt><dd>${present(r.facts.bluetooth)}</dd>
      <dt>Camera</dt><dd>${present(has("videoinput"))}</dd>
      <dt>Microphone</dt><dd>${present(has("audioinput"))}</dd>
      <dt>Speakers</dt><dd>${present(has("audiooutput") || devices.length === 0)}</dd>
      <dt>Touch ID</dt><dd>${esc(r.touch_id.detail)}</dd>
      <dt>Fans</dt><dd>${esc(fans(r.cooling.fans_rpm))}</dd>
      <dt>CPU temperature</dt><dd>${r.cooling.cpu_temp_c == null ? DASH : `${num(r.cooling.cpu_temp_c)} °C`}</dd>
    </dl>
    <p class="note">"Not found" for Wi-Fi or Bluetooth can also mean this macOS names the chip differently; check the menu bar before treating it as missing.</p>`;
  const bad = r.checks.filter((c) => c.status === "mismatch").map((c) => c.item);
  const compared = r.checks.filter((c) => c.status !== "unknown").length;
  if (bad.length) setResult("specs", "fail", `Doesn't match any configuration Apple sold for this model: ${bad.join(", ")}.`);
  else if (compared) setResult("specs", "pass", `${compared} of ${r.checks.length} parts compared; all match a configuration Apple sold.`);
  else setResult("specs", "info", "This model's specs aren't in the catalog, so nothing could be compared.");
  renderTouchId(r.touch_id);
}

// ---------- CPU stress ----------

interface CpuResult {
  bench_version: number; threads: number; seconds: number; single: number; multi_peak: number; multi_sustained: number;
  timeline: number[]; chunks: number; errors: number; stalled_threads: number;
  idle_cpu_c: number | null; max_cpu_c: number | null; idle_fans_rpm: number[]; max_fans_rpm: number[];
}

function spark(values: number[]): string {
  if (values.length < 2) return "";
  const max = Math.max(...values) || 1;
  const pts = values.map((v, i) => `${((i / (values.length - 1)) * 300).toFixed(1)},${(60 - (v / max) * 56).toFixed(1)}`).join(" ");
  return `<svg class="spark" viewBox="0 0 300 62" preserveAspectRatio="none" role="img" aria-label="Score per second"><polyline points="${pts}"/></svg>`;
}

async function runCpu(): Promise<void> {
  const btn = $<HTMLButtonElement>("cpu-run");
  const seconds = Number($<HTMLSelectElement>("cpu-len").value);
  btn.disabled = true;
  const t0 = Date.now();
  const tick = window.setInterval(() => {
    const left = Math.max(0, seconds - Math.round((Date.now() - t0) / 1000));
    $("cpu-status").textContent = `Running on every core… ${left} s left. The Mac will get warm and the fans may spin up.`;
  }, 500);
  try {
    const r = await invoke<CpuResult>("cpu_stress", { seconds });
    const drop = r.multi_peak ? (1 - r.multi_sustained / r.multi_peak) * 100 : 0;
    $("cpu-body").innerHTML = `<dl class="kv">
        <dt>One core</dt><dd><b>${num(r.single)}</b> points</dd>
        <dt>All ${r.threads} threads, at the start</dt><dd><b>${num(r.multi_peak)}</b> points</dd>
        <dt>All threads, at the end</dt><dd><b>${num(r.multi_sustained)}</b> points (${drop > 0 ? `${num(drop)}% slower once hot` : "no slowdown"})</dd>
        <dt>Wrong answers</dt><dd class="${r.errors ? "bad" : "ok"}">${num(r.errors)} of ${num(r.chunks)} checked</dd>
        <dt>Threads that stalled</dt><dd class="${r.stalled_threads ? "bad" : "ok"}">${r.stalled_threads}</dd>
        <dt>CPU temperature</dt><dd>${r.idle_cpu_c == null ? DASH : `${num(r.idle_cpu_c)} → ${num(r.max_cpu_c)} °C`}</dd>
        <dt>Fans</dt><dd>${esc(fans(r.idle_fans_rpm))} → ${esc(fans(r.max_fans_rpm))}</dd>
      </dl>${spark(r.timeline)}
      <p class="note">Points are this app's own units (benchmark v${r.bench_version}), not Geekbench. There are no reference runs for other Macs of this model yet, so the score can't be ranked; it is still useful to compare two Macs with this app.</p>`;
    const problems: string[] = [];
    if (r.errors) problems.push(`${r.errors} wrong answers under load`);
    if (r.stalled_threads) problems.push(`${r.stalled_threads} threads did no work`);
    const warnings: string[] = [];
    if (drop > 40) warnings.push(`${num(drop)}% slower once hot (check cooling)`);
    if ((r.max_cpu_c ?? 0) >= 100) warnings.push(`CPU reached ${num(r.max_cpu_c)} °C`);
    const score = `one core ${num(r.single)}, all cores ${num(r.multi_peak)} → ${num(r.multi_sustained)} points`;
    if (problems.length) setResult("cpu", "fail", `${problems.join("; ")}. ${score}.`);
    else if (warnings.length) setResult("cpu", "warn", `${warnings.join("; ")}. ${score}.`);
    else setResult("cpu", "pass", `All ${r.threads} threads ran ${r.seconds} s with every answer correct; ${score}.`);
  } catch (e) {
    $("cpu-body").textContent = `The stress test failed to run: ${e}`;
  } finally {
    clearInterval(tick);
    $("cpu-status").textContent = "";
    btn.disabled = false;
  }
}

// ---------- GPU stress (WebGL2, exact integer maths so answers can be checked) ----------

const GPU_SIZE = 1024;
const FRAG = `#version 300 es
precision highp float; precision highp int;
uniform uint seed; uniform int iters;
out uvec4 o;
void main() {
  uint x = (uint(gl_FragCoord.x) * 1973u + uint(gl_FragCoord.y) * 9277u + seed) | 1u;
  for (int i = 0; i < iters; i++) { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x = x * 1664525u + 1013904223u; }
  o = uvec4(x, 0u, 0u, 1u);
}`;
const VERT = `#version 300 es
void main() { vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2)); gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0); }`;

function expectedPixel(px: number, py: number, seed: number, iters: number): number {
  let x = ((Math.imul(px, 1973) + Math.imul(py, 9277) + seed) | 1) >>> 0;
  for (let i = 0; i < iters; i++) {
    x = (x ^ (x << 13)) >>> 0;
    x = (x ^ (x >>> 17)) >>> 0;
    x = (x ^ (x << 5)) >>> 0;
    x = (Math.imul(x, 1664525) + 1013904223) >>> 0;
  }
  return x;
}

async function runGpu(): Promise<void> {
  const btn = $<HTMLButtonElement>("gpu-run");
  const seconds = 30;
  const gl = document.createElement("canvas").getContext("webgl2", { powerPreference: "low-power" });
  if (!gl) {
    setResult("gpu", "warn", "WebGL 2 isn't available in this window, so the GPU couldn't be tested.");
    return;
  }
  btn.disabled = true;
  const shader = (type: number, src: string) => {
    const s = gl.createShader(type)!;
    gl.shaderSource(s, src);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s) ?? "shader error");
    return s;
  };
  try {
    const prog = gl.createProgram()!;
    gl.attachShader(prog, shader(gl.VERTEX_SHADER, VERT));
    gl.attachShader(prog, shader(gl.FRAGMENT_SHADER, FRAG));
    gl.linkProgram(prog);
    gl.useProgram(prog);
    const tex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA32UI, GPU_SIZE, GPU_SIZE);
    gl.bindFramebuffer(gl.FRAMEBUFFER, gl.createFramebuffer());
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, 0);
    gl.viewport(0, 0, GPU_SIZE, GPU_SIZE);
    const out = new Uint32Array(GPU_SIZE * GPU_SIZE * 4);
    const dbg = gl.getExtension("WEBGL_debug_renderer_info");
    const renderer = String(dbg ? gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER));

    let iters = 64, errors = 0, checked = 0, seed = 1;
    const perSecond: number[] = [];
    let secondWork = 0, secondStart = performance.now();
    const end = performance.now() + seconds * 1000;
    while (performance.now() < end) {
      const t = performance.now();
      gl.uniform1ui(gl.getUniformLocation(prog, "seed"), seed);
      gl.uniform1i(gl.getUniformLocation(prog, "iters"), iters);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      gl.readPixels(0, 0, GPU_SIZE, GPU_SIZE, gl.RGBA_INTEGER, gl.UNSIGNED_INT, out); // waits for the GPU
      const dt = performance.now() - t;
      for (let k = 0; k < 64; k++) {
        const px = (Math.random() * GPU_SIZE) | 0, py = (Math.random() * GPU_SIZE) | 0;
        if (out[(py * GPU_SIZE + px) * 4] !== expectedPixel(px, py, seed, iters)) errors++;
        checked++;
      }
      secondWork += GPU_SIZE * GPU_SIZE * iters;
      if (performance.now() - secondStart >= 1000) {
        perSecond.push(secondWork / ((performance.now() - secondStart) / 1000) / 1e8);
        secondWork = 0;
        secondStart = performance.now();
        $("gpu-status").textContent = `Running… ${Math.max(0, Math.round((end - performance.now()) / 1000))} s left.`;
      }
      // Aim for ~100 ms per draw: long enough to load every GPU core, short enough for the watchdog.
      iters = Math.max(16, Math.min(8192, Math.round(iters * (100 / Math.max(dt, 1)))));
      seed++;
      await new Promise((r) => setTimeout(r, 0));
    }
    const head = perSecond.slice(0, 5), tail = perSecond.slice(-5);
    const peak = Math.max(...head), sustained = tail.reduce((a, b) => a + b, 0) / (tail.length || 1);
    const drop = peak ? (1 - sustained / peak) * 100 : 0;
    $("gpu-body").innerHTML = `<dl class="kv">
        <dt>GPU</dt><dd>${esc(renderer)}</dd>
        <dt>At the start</dt><dd><b>${num(peak)}</b> points</dd>
        <dt>At the end</dt><dd><b>${num(sustained)}</b> points (${drop > 0 ? `${num(drop)}% slower once hot` : "no slowdown"})</dd>
        <dt>Wrong answers</dt><dd class="${errors ? "bad" : "ok"}">${num(errors)} of ${num(checked)} checked</dd>
      </dl>${spark(perSecond)}
      <p class="note">Runs a full-screen integer shader across every GPU core for ${seconds} s and spot-checks results against the CPU. Points are this app's own units.</p>`;
    const score = `${num(peak)} → ${num(sustained)} points`;
    if (errors) setResult("gpu", "fail", `${errors} wrong answers from the GPU under load; ${score}.`);
    else if (drop > 40) setResult("gpu", "warn", `${num(drop)}% slower once hot (check cooling); ${score}.`);
    else setResult("gpu", "pass", `Every checked answer was correct over ${seconds} s; ${score}.`);
  } catch (e) {
    $("gpu-body").textContent = `The GPU test failed to run: ${e}`;
  } finally {
    $("gpu-status").textContent = "";
    btn.disabled = false;
  }
}

// ---------- screen ----------

const SCREENS: [string, string][] = [
  ["#ffffff", "White: look for dark dots, yellow tint or blotches"],
  ["#000000", "Black: look for lit dots and light leaking at the edges"],
  ["#ff0000", "Red"], ["#00ff00", "Green"], ["#0000ff", "Blue"],
  ["#808080", "Grey: look for uneven patches or banding"],
  ["linear-gradient(90deg,#000,#fff)", "Gradient: should be smooth, without stripes"],
];

async function runScreen(): Promise<void> {
  const stage = $("stage");
  const win = window.__TAURI__.window?.getCurrentWindow();
  await win?.setFullscreen(true).catch(() => undefined);
  let i = 0;
  const show = () => {
    stage.style.background = SCREENS[i][0];
    stage.innerHTML = `<span class="stage-hint">${esc(SCREENS[i][1])} · ${i + 1}/${SCREENS.length} · click or → for next, Esc to stop</span>`;
  };
  const finish = async () => {
    stage.hidden = true;
    stage.onclick = null;
    window.removeEventListener("keydown", key, true);
    await win?.setFullscreen(false).catch(() => undefined);
    askUser("screen", $("screen-verdict"), "Did every colour look clean?", "No dead pixels, lines or blotches", "Saw dead pixels, lines, blotches or tint");
  };
  const next = (d: number) => {
    i += d;
    if (i >= SCREENS.length) return void finish();
    i = Math.max(0, i);
    show();
  };
  const key = (e: KeyboardEvent) => {
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape") void finish();
    else if (e.key === "ArrowLeft") next(-1);
    else next(1);
  };
  stage.hidden = false;
  stage.onclick = () => next(1);
  window.addEventListener("keydown", key, true);
  show();
}

// ---------- keyboard ----------

const ROWS: string[][] = [
  ["Escape", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12"],
  ["Backquote", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8", "Digit9", "Digit0", "Minus", "Equal", "Backspace"],
  ["Tab", "KeyQ", "KeyW", "KeyE", "KeyR", "KeyT", "KeyY", "KeyU", "KeyI", "KeyO", "KeyP", "BracketLeft", "BracketRight", "Backslash"],
  ["CapsLock", "KeyA", "KeyS", "KeyD", "KeyF", "KeyG", "KeyH", "KeyJ", "KeyK", "KeyL", "Semicolon", "Quote", "Enter"],
  ["ShiftLeft", "IntlBackslash", "KeyZ", "KeyX", "KeyC", "KeyV", "KeyB", "KeyN", "KeyM", "Comma", "Period", "Slash", "ShiftRight"],
  ["Fn", "ControlLeft", "AltLeft", "MetaLeft", "Space", "MetaRight", "AltRight", "ArrowLeft", "ArrowUp", "ArrowDown", "ArrowRight"],
];
const LABELS: Record<string, string> = {
  Escape: "esc", Backquote: "`", Minus: "-", Equal: "=", Backspace: "delete", Tab: "tab", BracketLeft: "[", BracketRight: "]",
  Backslash: "\\", CapsLock: "caps", Semicolon: ";", Quote: "'", Enter: "return", ShiftLeft: "shift", ShiftRight: "shift",
  IntlBackslash: "§ ISO", Comma: ",", Period: ".", Slash: "/", Fn: "fn", ControlLeft: "control", AltLeft: "option",
  MetaLeft: "cmd", Space: "space", MetaRight: "cmd", AltRight: "option", ArrowLeft: "←", ArrowUp: "↑", ArrowDown: "↓", ArrowRight: "→",
};
/** Can't be seen by apps (fn) or only exists on ISO keyboards. */
const OPTIONAL = new Set(["Fn", "IntlBackslash"]);
const keyLabel = (c: string) => LABELS[c] ?? c.replace(/^Key|^Digit/, "");

function runKeyboard(): void {
  const body = $("kb-body");
  const pressed = new Set<string>();
  body.innerHTML = `<p class="note">Press every key once. Hold <b>fn</b> for F1–F12 (otherwise they change brightness and volume). The fn key itself and the Touch ID / power button can't be seen by apps.</p>
    <div class="kbd">${ROWS.map((r) => `<div class="kbd-row">${r.map((c) => `<span class="key ${OPTIONAL.has(c) ? "optional" : ""} k-${c}" data-code="${c}">${esc(keyLabel(c))}</span>`).join("")}</div>`).join("")}</div>
    <p><span id="kb-count"></span> <button id="kb-done">Done</button></p>`;
  const required = ROWS.flat().filter((c) => !OPTIONAL.has(c));
  const update = () => ($("kb-count").textContent = `${required.filter((c) => pressed.has(c)).length} of ${required.length} keys pressed.`);
  const down = (e: KeyboardEvent) => {
    e.preventDefault();
    e.stopPropagation();
    pressed.add(e.code);
    body.querySelector(`[data-code="${CSS.escape(e.code)}"]`)?.classList.add("hit");
    update();
  };
  window.addEventListener("keydown", down, true);
  update();
  $("kb-done").onclick = () => {
    window.removeEventListener("keydown", down, true);
    const missing = required.filter((c) => !pressed.has(c));
    if (!missing.length) setResult("keyboard", "pass", `All ${required.length} keys registered.`);
    else setResult("keyboard", "fail", `${missing.length} keys never registered: ${missing.map(keyLabel).join(" ")}.`);
    $("kb-done").remove();
  };
}

// ---------- trackpad ----------

function runTrackpad(): void {
  const COLS = 24, ROWS_ = 12;
  const body = $("tp-body");
  body.innerHTML = `<p class="note">Slide one finger over the whole box until it's all green. Then click, right-click (two-finger click), scroll with two fingers, and press firmly for a Force Click.</p>
    <div id="tp-pad" class="pad">${'<i></i>'.repeat(COLS * ROWS_)}</div>
    <p id="tp-state"></p><button id="tp-done">Done</button>`;
  const pad = $("tp-pad");
  const cells = [...pad.children] as HTMLElement[];
  const seen = new Set<number>();
  const got = { click: false, right: false, scroll: false, force: false };
  const update = () => {
    $("tp-state").innerHTML = `Surface ${Math.round((seen.size / cells.length) * 100)}% · ${(["click", "right", "scroll", "force"] as const)
      .map((k) => `<span class="${got[k] ? "ok" : "muted"}">${got[k] ? "✓" : "○"} ${{ click: "click", right: "right-click", scroll: "two-finger scroll", force: "Force Click" }[k]}</span>`)
      .join(" · ")}`;
  };
  pad.addEventListener("pointermove", (e) => {
    const r = pad.getBoundingClientRect();
    const i = Math.min(ROWS_ - 1, Math.floor(((e.clientY - r.top) / r.height) * ROWS_)) * COLS + Math.min(COLS - 1, Math.floor(((e.clientX - r.left) / r.width) * COLS));
    if (i >= 0 && !seen.has(i)) {
      seen.add(i);
      cells[i].classList.add("hit");
      update();
    }
  });
  pad.addEventListener("click", () => ((got.click = true), update()));
  pad.addEventListener("contextmenu", (e) => (e.preventDefault(), (got.right = true), update()));
  pad.addEventListener("wheel", (e) => (e.preventDefault(), (got.scroll = true), update()), { passive: false });
  pad.addEventListener("webkitmouseforcedown", () => ((got.force = true), update()));
  update();
  $("tp-done").onclick = () => {
    const missing = [
      seen.size < cells.length * 0.98 && `${cells.length - seen.size} spots on the surface never responded`,
      !got.click && "click", !got.right && "right-click", !got.scroll && "two-finger scroll",
    ].filter(Boolean);
    const force = got.force ? " Force Click worked." : " Force Click wasn't detected (some Macs and settings don't report it).";
    if (!missing.length) setResult("trackpad", got.force ? "pass" : "warn", `Whole surface, click, right-click and scroll worked.${force}`);
    else setResult("trackpad", "fail", `Didn't register: ${missing.join(", ")}.${force}`);
    $("tp-done").remove();
  };
}

// ---------- speakers ----------

let audio: AudioContext | null = null;
const ctx = () => (audio ??= new AudioContext());

function tone(pan: number, from: number, to: number, seconds: number): void {
  const a = ctx();
  const osc = new OscillatorNode(a, { frequency: from });
  const gain = new GainNode(a, { gain: 0 });
  const panner = new StereoPannerNode(a, { pan });
  osc.connect(gain).connect(panner).connect(a.destination);
  const t = a.currentTime;
  gain.gain.linearRampToValueAtTime(0.25, t + 0.05);
  gain.gain.setValueAtTime(0.25, t + seconds - 0.1);
  gain.gain.linearRampToValueAtTime(0, t + seconds);
  if (to !== from) osc.frequency.exponentialRampToValueAtTime(to, t + seconds);
  osc.start(t);
  osc.stop(t + seconds);
}

// ---------- microphone ----------

async function runMic(): Promise<void> {
  const body = $("mic-body");
  let stream: MediaStream;
  try {
    stream = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false } });
  } catch (e) {
    setResult("mic", "fail", `Couldn't open the microphone: ${e}. If you clicked Don't Allow, enable it in System Settings → Privacy & Security → Microphone.`);
    return;
  }
  const a = ctx();
  await a.resume();
  const src = a.createMediaStreamSource(stream);
  // ScriptProcessor is deprecated but needs no extra script file, which the strict CSP would block.
  const proc = a.createScriptProcessor(4096, 1, 1);
  const chunks: Float32Array<ArrayBuffer>[] = [];
  let peak = 0;
  body.innerHTML = `<p>Recording 3 seconds — talk or tap near the Mac.</p><div class="bar-track"><div id="mic-level" class="bar-fill" style="width:0"></div></div>`;
  proc.onaudioprocess = (e) => {
    const d = e.inputBuffer.getChannelData(0);
    chunks.push(new Float32Array(d));
    let m = 0;
    for (const v of d) m = Math.max(m, Math.abs(v));
    peak = Math.max(peak, m);
    $("mic-level").style.width = `${Math.min(100, m * 200)}%`;
  };
  src.connect(proc).connect(a.destination); // the processor outputs silence
  await new Promise((r) => setTimeout(r, 3000));
  proc.disconnect();
  src.disconnect();
  stream.getTracks().forEach((t) => t.stop());
  const total = chunks.reduce((n, c) => n + c.length, 0);
  const buf = a.createBuffer(1, total, a.sampleRate);
  let at = 0;
  for (const c of chunks) buf.copyToChannel(c, 0, (at += c.length) - c.length);
  body.innerHTML = `<p>${peak < 0.01 ? `<span class="warn">Almost no sound was picked up.</span>` : `Loudest level ${num(peak * 100)}%.`} <button id="mic-play">Play it back</button></p><div id="mic-verdict"></div>`;
  $("mic-play").onclick = () => {
    const s = a.createBufferSource();
    s.buffer = buf;
    s.connect(a.destination);
    s.start();
  };
  askUser("mic", $("mic-verdict"), "Did the playback sound clear?", "Clear recording", "Silent, crackly or muffled");
}

// ---------- camera ----------

async function runCamera(): Promise<void> {
  const body = $("cam-body");
  let stream: MediaStream;
  try {
    stream = await navigator.mediaDevices.getUserMedia({ video: true });
  } catch (e) {
    setResult("camera", "fail", `Couldn't open the camera: ${e}. If you clicked Don't Allow, enable it in System Settings → Privacy & Security → Camera.`);
    return;
  }
  body.innerHTML = `<video id="cam-video" autoplay playsinline muted></video><div id="cam-verdict"></div>`;
  const v = $<HTMLVideoElement>("cam-video");
  v.srcObject = stream;
  const s = stream.getVideoTracks()[0]?.getSettings();
  const size = s?.width ? ` (${s.width} × ${s.height})` : "";
  askUser("camera", $("cam-verdict"), `Is the picture sharp, with no spots, lines or wrong colours?${size}`, `Camera picture is clear${size}`, "Camera picture has a problem", () => {
    stream.getTracks().forEach((t) => t.stop());
    v.remove();
  });
}

// ---------- Touch ID ----------

function renderTouchId(t: TouchId): void {
  $("tid-body").innerHTML = `<p>${esc(t.detail)}</p>${t.status === "ready" ? `<button id="tid-run">Test with a finger</button>` : ""}`;
  if (t.status === "absent") setResult("touchid", "info", t.detail);
  else if (t.status === "no_fingerprints") setResult("touchid", "info", t.detail);
  const btn = document.getElementById("tid-run") as HTMLButtonElement | null;
  if (btn)
    btn.onclick = async () => {
      btn.disabled = true;
      const r = await invoke<TouchId>("touch_id_test");
      setResult("touchid", r.status === "passed" ? "pass" : r.status === "failed" ? "fail" : "warn", r.detail);
      $("tid-body").querySelector("p")!.textContent = r.detail;
      btn.disabled = false;
    };
}

// ---------- page ----------

const card = (id: string, title: string, intro: string, controls: string) =>
  `<article class="test" id="t-${id}"><h3>${esc(title)}</h3><p class="note">${intro}</p><div class="controls no-print">${controls}</div><div class="body" id="${id}-body"></div></article>`;

export function initTests(): void {
  $("panel-test").innerHTML = `<table id="test-results" class="results"></table>
    <p class="note no-print">Each test runs only when you start it. Nothing is recorded or saved; results go into Copy Summary, Export JSON and Print.</p>
    <div class="tests">
      ${card("specs", "Specs vs database", "What the hardware reports, compared with the configurations Apple sold for this model.", "")}
      ${card("cpu", "CPU stress test", "Loads every core with work whose answers are known, and checks each one: a wrong answer under heat means faulty hardware.",
        `<label>Length <select id="cpu-len"><option value="30">30 seconds</option><option value="120" selected>2 minutes</option><option value="600">10 minutes</option></select></label> <button id="cpu-run">Start</button> <span id="cpu-status" class="muted"></span>`)}
      ${card("gpu", "GPU stress test", "Loads every GPU core for 30 seconds and spot-checks its answers. On Macs with two GPUs it uses the built-in one: it never wakes the discrete AMD GPU, a common failure on those models.", `<button id="gpu-run">Start</button> <span id="gpu-status" class="muted"></span>`)}
      ${card("screen", "Screen", "Full-screen colours to spot dead pixels, lines, backlight bleed and tint.", `<button id="screen-run">Start</button><div id="screen-verdict"></div>`)}
      ${card("kb", "Keyboard", "Lights up each key as you press it.", `<button id="kb-run">Start</button>`)}
      ${card("tp", "Trackpad", "Checks the whole surface, clicks, scrolling and Force Click.", `<button id="tp-run">Start</button>`)}
      ${card("spk", "Speakers", "Turn the volume up. Each side should play on its own; listen for rattles or buzz during the sweep.",
        `<button id="spk-left">Left</button> <button id="spk-right">Right</button> <button id="spk-both">Both</button> <button id="spk-sweep">Sweep 40 Hz – 16 kHz</button><div id="spk-verdict"></div>`)}
      ${card("mic", "Microphone", "Records 3 seconds (kept in memory only) and plays it back. macOS asks for permission the first time.", `<button id="mic-run">Record</button>`)}
      ${card("cam", "Camera", "Shows the camera live. macOS asks for permission the first time; nothing is recorded.", `<button id="cam-run">Start</button>`)}
      ${card("tid", "Touch ID", "Tests the sensor with your finger. Needs a fingerprint set up in System Settings; without one the sensor can't be confirmed.", "")}
    </div>`;
  renderResults();
  $("test-results").addEventListener("click", (e) => {
    const a = (e.target as HTMLElement).closest<HTMLAnchorElement>("a.jump");
    if (!a) return;
    e.preventDefault();
    const id = a.getAttribute("href")!.slice(3);
    const map: Record<string, string> = { keyboard: "kb", trackpad: "tp", speakers: "spk", camera: "cam", touchid: "tid" };
    document.getElementById(`t-${map[id] ?? id}`)?.scrollIntoView({ behavior: "smooth" });
  });
  $("cpu-run").onclick = () => void runCpu();
  $("gpu-run").onclick = () => void runGpu();
  $("screen-run").onclick = () => void runScreen();
  $("kb-run").onclick = runKeyboard;
  $("tp-run").onclick = runTrackpad;
  $("spk-left").onclick = () => tone(-1, 440, 440, 1.2);
  $("spk-right").onclick = () => tone(1, 660, 660, 1.2);
  $("spk-both").onclick = () => tone(0, 520, 520, 1.2);
  $("spk-sweep").onclick = () => tone(0, 40, 16000, 8);
  askUser("speakers", $("spk-verdict"), "After trying each button:", "Left and right both clear", "Silent side, rattle, buzz or distortion");
  $("mic-run").onclick = () => void runMic();
  $("cam-run").onclick = () => void runCamera();
  void runSpecs().catch((e) => toast(`Specs check failed: ${e}`)).then(runSmoke);
}

/** CI only: GitHub's Macs are VMs with no camera, keys or Touch ID, so this checks the
 *  tests' own code: real CPU and GPU runs, and the keyboard test fed synthetic key presses. */
async function runSmoke(): Promise<void> {
  if (!(await invoke<boolean>("smoke_mode"))) return;
  document.getElementById("tab-test")!.click();
  $<HTMLSelectElement>("cpu-len").innerHTML = `<option value="20">20 s</option>`;
  await runCpu();
  await runGpu();
  runKeyboard();
  for (const c of ROWS.flat()) window.dispatchEvent(new KeyboardEvent("keydown", { code: c }));
  $("kb-done").click();
  for (const [id, r] of results) await invoke("smoke_log", { line: `${id} ${r.status}: ${r.detail}` });
  await invoke("smoke_log", { line: "done" });
}
