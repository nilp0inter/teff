#!/usr/bin/env node
// Builds the hosted browser engine: compiles teff-wasm for
// wasm32-unknown-unknown, generates matching web bindings, and publishes the
// generated files under a content-addressed directory together with
// engine-manifest.json. The manifest is the only engine source the application
// accepts, so runtime configuration can never select an arbitrary engine URL.
//
// Build-only input: TEFF_PREBUILT_ENGINE_DIR skips the Rust build and copies a
// prebuilt generated directory (used by Docker's separate WASM stage). Its
// files are checked before copying. Runtime never reads this variable.

import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const uiRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = resolve(uiRoot, "..", "..", "..");

const GENERATED_FILES = ["teff_wasm.js", "teff_wasm_bg.wasm", "teff_wasm.d.ts"];

function fail(message) {
  console.error(`build-engine: ${message}`);
  process.exit(1);
}

function run(command, args, cwd) {
  const result = spawnSync(command, args, { cwd, stdio: "inherit" });
  if (result.error) fail(`${command} failed: ${result.error.message}`);
  if (result.status !== 0) fail(`${command} ${args.join(" ")} exited ${result.status}`);
}

function findWasmBindgen() {
  if (process.env.WASM_BINDGEN) return process.env.WASM_BINDGEN;
  const which = spawnSync("wasm-bindgen", ["--version"], { encoding: "utf8" });
  if (!which.error && which.status === 0) return "wasm-bindgen";
  fail("wasm-bindgen CLI not found; install version 0.2.130 or set WASM_BINDGEN");
}

// Pinned in crates/teff-wasm/Cargo.toml; the CLI must match exactly.
const EXPECTED_BINDGEN = "0.2.130";

function bindgenVersion(bin) {
  const version = spawnSync(bin, ["--version"], { encoding: "utf8" });
  const match = /(\d+\.\d+\.\d+)/.exec(version.stdout ?? "");
  return match ? match[1] : null;
}

function digest(files) {
  const hash = createHash("sha256");
  for (const file of files) hash.update(readFileSync(file));
  return hash.digest("hex");
}

const staging = join(uiRoot, "node_modules", ".teff-engine-staging");
rmSync(staging, { recursive: true, force: true });
mkdirSync(staging, { recursive: true });

const prebuilt = process.env.TEFF_PREBUILT_ENGINE_DIR;
if (prebuilt) {
  const dir = resolve(prebuilt);
  if (!existsSync(dir) || !statSync(dir).isDirectory()) {
    fail(`TEFF_PREBUILT_ENGINE_DIR is not a directory: ${dir}`);
  }
  for (const file of GENERATED_FILES) {
    const source = join(dir, file);
    if (!existsSync(source) || statSync(source).size === 0) {
      fail(`prebuilt engine directory is missing generated file: ${file}`);
    }
    copyFileSync(source, join(staging, file));
  }
  console.log(`build-engine: using prebuilt engine from ${dir}`);
} else {
  run(
    "cargo",
    ["build", "--locked", "--release", "-p", "teff-wasm", "--target", "wasm32-unknown-unknown"],
    repoRoot,
  );
  const wasmPath = join(
    repoRoot,
    "target",
    "wasm32-unknown-unknown",
    "release",
    "teff_wasm.wasm",
  );
  if (!existsSync(wasmPath)) fail(`engine artifact missing: ${wasmPath}`);
  const bindgen = findWasmBindgen();
  const version = bindgenVersion(bindgen);
  if (version !== EXPECTED_BINDGEN) {
    fail(`wasm-bindgen CLI ${version ?? "?"} does not match pinned ${EXPECTED_BINDGEN}`);
  }
  run(bindgen, ["--target", "web", "--out-dir", staging, wasmPath]);
}

const generated = GENERATED_FILES.map((file) => join(staging, file));
for (const file of generated) {
  if (!existsSync(file) || statSync(file).size === 0) {
    fail(`generated engine file missing: ${file}`);
  }
}
const engineRevision = digest(generated);

const publicDir = join(uiRoot, "public-hosted");
const engineRoot = join(publicDir, "engine");
const engineDir = join(engineRoot, engineRevision);
mkdirSync(engineRoot, { recursive: true });
for (const entry of readdirSync(engineRoot)) {
  if (entry !== engineRevision) {
    rmSync(join(engineRoot, entry), { recursive: true, force: true });
  }
}
rmSync(engineDir, { recursive: true, force: true });
mkdirSync(engineDir, { recursive: true });
for (const file of generated) copyFileSync(file, join(engineDir, basename(file)));

const manifest = {
  engine_url: `/engine/${engineRevision}/teff_wasm.js`,
  engine_revision: engineRevision,
};
writeFileSync(join(publicDir, "engine-manifest.json"), `${JSON.stringify(manifest, null, 2)}\n`);
console.log(`build-engine: engine ${engineRevision.slice(0, 12)} -> public-hosted/engine-manifest.json`);
