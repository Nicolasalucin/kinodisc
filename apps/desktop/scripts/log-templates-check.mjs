#!/usr/bin/env node
// Keeps the app's log translations in step with the engine.
//
//   node scripts/log-templates-check.mjs           # report
//   node scripts/log-templates-check.mjs --strict  # exit 1 on any problem
//
// 1. Every LOG_TEMPLATES entry in src/lib/i18n/diagnostics.ts must still be
//    produced by a `log(events, format!("…"))` line of crates/kinodisc-render.
// 2. Every such engine log line must have a template, so it is translated.
// 3. Every JOB_STAGES label must still be sent by the engine as a stage.
//
// Templates use `{}` or `{name}` placeholders like Rust's format!. A line
// built with count(n, "botón", "botones") is written in the template with the
// word ("{} botones") and in Rust as one placeholder: both directions accept
// that, by matching either side's pattern against the other's sample text.
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const app = fileURLToPath(new URL("..", import.meta.url));
const repo = join(app, "..", "..");
const strict = process.argv.includes("--strict");

function walk(dir, out = []) {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) {
      if (name !== "target" && name !== "tests") walk(path, out);
    } else if (name.endsWith(".rs")) out.push(path);
  }
  return out;
}

// --- the app side -------------------------------------------------------
const diagnostics = readFileSync(join(app, "src", "lib", "i18n", "diagnostics.ts"), "utf8");

function block(name, open, close) {
  const start = diagnostics.indexOf(name);
  if (start < 0) throw new Error(`${name} not found in diagnostics.ts`);
  const from = diagnostics.indexOf(open, start);
  const to = diagnostics.indexOf(close, from);
  return diagnostics.slice(from, to);
}

const stringLiteral = /"((?:[^"\\]|\\.)*)"/g;
const unescape = (s) => s.replace(/\\(["\\])/g, "$1");

const templates = [];
for (const line of block("const LOG_TEMPLATES", "[", "\n];").split("\n")) {
  const first = [...line.matchAll(stringLiteral)][0];
  if (first) templates.push(unescape(first[1]));
}
const stages = [...block("const JOB_STAGES", "[", "]);").matchAll(stringLiteral)].map((m) => unescape(m[1]));

// --- the engine side ----------------------------------------------------
const renderSources = walk(join(repo, "crates", "kinodisc-render", "src"));
const engineLines = [];
const engineLiterals = [];
const stageLines = new Set();
for (const file of renderSources) {
  const text = readFileSync(file, "utf8").split("#[cfg(test)]")[0];
  // Every string literal of the engine: a log line is often built with
  // format!() in a variable or an if/else before it reaches log().
  for (const m of text.matchAll(stringLiteral)) engineLiterals.push(unescape(m[1]));
  // log(&events, format!("…") / log(events, "…".to_string()) spanning lines
  for (const m of text.matchAll(/\blog\(\s*&?\w+\s*,\s*(?:format!\(\s*)?"((?:[^"\\]|\\.)*)"/g)) {
    engineLines.push(unescape(m[1]));
  }
  // A char literal such as '"' puts the plain literal scan out of step for
  // the rest of a file: the strings right after format!( count anyway.
  for (const m of text.matchAll(/\bformat!\(\s*"((?:[^"\\]|\\.)*)"/g)) engineLiterals.push(unescape(m[1]));
  // stage labels: JobEventKind::Stage { label: "…" } or stage(&events, "…")
  for (const m of text.matchAll(/JobStage::\w+\s*,\s*(?:format!\(\s*)?"((?:[^"\\]|\\.)*)"/g)) stageLines.add(unescape(m[1]));
  for (const m of text.matchAll(/label:\s*(?:format!\(\s*)?"((?:[^"\\]|\\.)*)"/g)) stageLines.add(unescape(m[1]));
}
engineLiterals.push(...engineLines);

const escapeRe =(s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const toRegex = (s) => new RegExp("^" + s.split(/\{[^}]*\}/).map(escapeRe).join("(.+?)") + "$");
const sample = (s) => s.replace(/\{[^}]*\}/g, "X");
const placeholders = (s) => (s.match(/\{[^}]*\}/g) || []).length;
const fixedText = (s) => s.split(/\{[^}]*\}/).join("").replace(/\s+/g, " ").trim();

function matches(template, line) {
  if (placeholders(template) !== placeholders(line)) return false;
  return toRegex(template).test(sample(line)) || toRegex(line).test(sample(template));
}

// A template only counts as produced when the engine line also shares its
// words: «Episodio AVCHD {}/{}» must not pass because «Episodio {}/{}» exists.
const bare = (s) => s.replace(/[(){}«»:.,;]/g, "");
// The singular/plural words passed to kinodisc_domain::count(n, "…", "…").
const countWords = [];
for (const file of renderSources) {
  const text = readFileSync(file, "utf8");
  for (const m of text.matchAll(/count\(\s*[^,]+,\s*"([^"]*)",\s*"([^"]*)"\s*\)/g)) countWords.push(bare(m[1]), bare(m[2]));
}

// «(1 menú)» is the singular a count() placeholder writes: match it as one.
const asCount = (template) => template.replace(/\b1 (?=[^\s{}]+)/g, "{} ");

function produced(template) {
  return engineLiterals.some((line) => {
    if (!matches(template, line) && !matches(asCount(template), line)) return false;
    const words = bare(fixedText(template)).split(" ").filter((w) => w.length > 2);
    const own = bare(fixedText(line));
    return words.every((w) => own.includes(w) || countWords.some((c) => c.split(" ").includes(w)));
  });
}

const problems = [];
for (const template of templates) {
  if (!produced(template)) problems.push(`template with no engine line: ${template}`);
}
for (const line of engineLines) {
  if (!templates.some((template) => matches(template, line))) problems.push(`engine line with no template: ${line}`);
}
for (const label of stages) {
  // A stage call may have a comment between its arguments: the label as an
  // engine literal is enough.
  if (!stageLines.has(label) && !engineLiterals.includes(label)) problems.push(`job stage the engine never sends: ${label}`);
}

console.log(`log templates: ${templates.length}, engine log lines: ${engineLines.length}, job stages: ${stages.length}`);
for (const problem of problems) console.log(`  - ${problem}`);
if (problems.length === 0) console.log("  all in step");
if (strict && problems.length > 0) process.exit(1);
