// Inventory of every interactive control of the Kinodisc webview, so a QA run
// can prove it pressed each one. Talks to the walkthrough build over CDP
// (port 9333, see SKILL.md); never clicks anything by itself except `click`.
//
//   node inventory.mjs snap <inventory.json> <screen>        add the visible controls of the current screen
//   node inventory.mjs list <inventory.json> [screen]        controls and their status
//   node inventory.mjs click <inventory.json> <key>          click one control by key (re-found in the page)
//   node inventory.mjs mark <inventory.json> <key> <ok|fail|na> [note]
//   node inventory.mjs report <inventory.json>               coverage per screen; exit 1 if anything is untested
//
// A key is "<screen>|<role>|<name>#<n>", where <name> is the accessible name
// (aria-label, the visible text, title, placeholder or name) and <n> counts
// controls with the same role and name on that screen.
import { existsSync, readFileSync, writeFileSync } from "node:fs";

const [cmd, file, a, b, ...rest] = process.argv.slice(2);
if (!cmd || !file) {
  console.error("usage: inventory.mjs snap|list|click|mark|report <inventory.json> ...");
  process.exit(2);
}

const load = () => (existsSync(file) ? JSON.parse(readFileSync(file, "utf8")) : { controls: {} });
const save = (inv) => writeFileSync(file, JSON.stringify(inv, null, 1));

// The same enumeration runs for `snap` and `click`, so keys match.
const ENUMERATE = `(() => {
  const sel = 'button, a[href], input, select, textarea, summary, [contenteditable="true"], ' +
    '[role=button], [role=menuitem], [role=menuitemcheckbox], [role=menuitemradio], [role=tab], ' +
    '[role=checkbox], [role=radio], [role=switch], [role=slider], [role=option], [role=combobox], [role=spinbutton]';
  const visible = (el) => {
    const r = el.getBoundingClientRect();
    const s = getComputedStyle(el);
    return r.width > 0 && r.height > 0 && s.visibility !== 'hidden' && s.display !== 'none';
  };
  const nameOf = (el) => (el.getAttribute('aria-label') || (el.innerText || '').trim().split('\\n')[0] ||
    el.getAttribute('title') || el.getAttribute('placeholder') || el.getAttribute('name') ||
    (el.tagName === 'INPUT' ? el.type : '') || el.id || '?').trim().slice(0, 80);
  const roleOf = (el) => el.getAttribute('role') || (el.tagName === 'INPUT' ? 'input:' + el.type : el.tagName.toLowerCase());
  const seen = {};
  const out = [];
  for (const el of document.querySelectorAll(sel)) {
    if (!visible(el)) continue;
    const role = roleOf(el), name = nameOf(el);
    const base = role + '|' + name;
    seen[base] = (seen[base] || 0) + 1;
    const r = el.getBoundingClientRect();
    out.push({ id: base + '#' + seen[base], role, name,
      disabled: !!(el.disabled || el.getAttribute('aria-disabled') === 'true'),
      x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height) });
    el.dataset.kdInv = base + '#' + seen[base];
  }
  return out;
})()`;

async function connect() {
  const list = await (await fetch("http://127.0.0.1:9333/json")).json();
  const page = list.find((entry) => entry.type === "page");
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  let id = 0;
  const pending = new Map();
  ws.onmessage = (event) => {
    const msg = JSON.parse(event.data);
    if (msg.id && pending.has(msg.id)) {
      pending.get(msg.id)(msg);
      pending.delete(msg.id);
    }
  };
  await new Promise((resolve) => (ws.onopen = resolve));
  const evaluate = (expression) =>
    new Promise((resolve, reject) => {
      const n = ++id;
      pending.set(n, (msg) => {
        if (msg.result?.exceptionDetails) reject(new Error(JSON.stringify(msg.result.exceptionDetails).slice(0, 400)));
        else resolve(msg.result?.result?.value);
      });
      ws.send(JSON.stringify({ id: n, method: "Runtime.evaluate", params: { expression, awaitPromise: true, returnByValue: true } }));
    });
  return { evaluate, close: () => ws.close() };
}

const inv = load();

if (cmd === "snap") {
  const screen = a;
  if (!screen) throw new Error("snap needs a screen name");
  const page = await connect();
  const found = await page.evaluate(ENUMERATE);
  page.close();
  let added = 0;
  for (const c of found) {
    const key = `${screen}|${c.id}`;
    if (!inv.controls[key]) {
      inv.controls[key] = { screen, role: c.role, name: c.name, disabled: c.disabled, status: "untested", note: "" };
      added += 1;
    }
  }
  save(inv);
  console.log(`${screen}: ${found.length} visible controls, ${added} new in the inventory`);
} else if (cmd === "list") {
  for (const [key, c] of Object.entries(inv.controls)) {
    if (!a || c.screen === a) console.log(`${c.status.padEnd(8)} ${key}${c.disabled ? "  (disabled)" : ""}${c.note ? "  — " + c.note : ""}`);
  }
} else if (cmd === "click") {
  const key = a;
  const c = inv.controls[key];
  if (!c) throw new Error(`no such key: ${key}`);
  const id = key.slice(c.screen.length + 1);
  const page = await connect();
  await page.evaluate(ENUMERATE);
  const result = await page.evaluate(`(() => {
    const el = document.querySelector('[data-kd-inv="' + CSS.escape(${JSON.stringify(id)}) + '"]');
    if (!el) return 'not on screen';
    el.scrollIntoView({ block: 'center' });
    el.click();
    return 'clicked';
  })()`);
  page.close();
  console.log(result);
} else if (cmd === "mark") {
  const key = a;
  const status = b;
  if (!inv.controls[key]) throw new Error(`no such key: ${key}`);
  if (!["ok", "fail", "na"].includes(status)) throw new Error("status must be ok, fail or na");
  if (status === "na" && rest.length === 0) throw new Error("na needs a reason");
  inv.controls[key].status = status;
  inv.controls[key].note = rest.join(" ");
  save(inv);
  console.log(`${key}: ${status}`);
} else if (cmd === "report") {
  const by = {};
  for (const c of Object.values(inv.controls)) {
    by[c.screen] ??= { total: 0, ok: 0, fail: 0, na: 0, untested: 0 };
    by[c.screen].total += 1;
    by[c.screen][c.status] += 1;
  }
  let untested = 0;
  console.log("screen | total | ok | fail | n/a | untested");
  for (const [screen, s] of Object.entries(by)) {
    console.log(`${screen} | ${s.total} | ${s.ok} | ${s.fail} | ${s.na} | ${s.untested}`);
    untested += s.untested;
  }
  const all = Object.values(inv.controls).length;
  console.log(`coverage: ${all - untested}/${all} controls pressed or justified`);
  process.exit(untested > 0 || all === 0 ? 1 : 0);
} else {
  console.error(`unknown command ${cmd}`);
  process.exit(2);
}
