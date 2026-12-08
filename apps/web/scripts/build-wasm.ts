// Builds crates/wasm (the chart) into src/wasm-pkg/ for the web app:
//   cargo build -p candela-wasm --target wasm32-unknown-unknown --release
//   wasm-bindgen --target web --out-dir src/wasm-pkg
//
// The output is git-ignored and picked up through `import.meta.glob` in
// src/chart/engine.ts, so `pnpm typecheck|build` work without Rust; the chart
// area then shows how to build the engine. Needs the wasm32 target
// (`rustup target add wasm32-unknown-unknown`) and wasm-bindgen-cli matching the
// `wasm-bindgen` version in Cargo.lock (`cargo install wasm-bindgen-cli --version <v>`).
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, "../../..");
const out = resolve(here, "../src/wasm-pkg");
const debug = process.argv.includes("--debug");

const run = (cmd: string, args: string[]) =>
  execFileSync(cmd, args, { cwd: repo, stdio: "inherit" });

const metadata = JSON.parse(
  execFileSync("cargo", ["metadata", "--format-version", "1", "--no-deps"], {
    cwd: repo,
    encoding: "utf8",
  }),
) as { target_directory: string };

// Fail early with a helpful message if the CLI and the crate disagree.
const lock = readFileSync(join(repo, "Cargo.lock"), "utf8");
const locked = /name = "wasm-bindgen"\nversion = "([^"]+)"/.exec(lock)?.[1];
let cli = "";
try {
  cli = execFileSync("wasm-bindgen", ["--version"], { encoding: "utf8" }).trim();
} catch {
  console.error(
    `wasm-bindgen CLI not found. Install it with: cargo install wasm-bindgen-cli --version ${locked ?? "<see Cargo.lock>"}`,
  );
  process.exit(1);
}
if (locked && !cli.endsWith(locked)) {
  console.error(`${cli} does not match wasm-bindgen ${locked} in Cargo.lock.`);
  console.error(`Install it with: cargo install wasm-bindgen-cli --version ${locked}`);
  process.exit(1);
}

const profile = debug ? "debug" : "release";
run("cargo", [
  "build",
  "-p",
  "candela-wasm",
  "--target",
  "wasm32-unknown-unknown",
  ...(debug ? [] : ["--release"]),
]);

mkdirSync(out, { recursive: true });
const wasm = join(
  metadata.target_directory,
  "wasm32-unknown-unknown",
  profile,
  "candela_wasm.wasm",
);
run("wasm-bindgen", [
  "--target",
  "web",
  "--out-dir",
  out,
  "--out-name",
  "candela_wasm",
  wasm,
]);
console.log(`build-wasm: wrote ${out}`);
