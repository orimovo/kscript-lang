const { spawnSync } = require("node:child_process");
const tool = process.env.INPUT_COMPONENT;
const args = new Map([
  ["maelstrom-broker", []],
  ["maelstrom-worker", ["--slots", "4", "--cache-size", "5GB"]],
  ["maelstrom-admin", ["stop"]],
  ["cargo-maelstrom", ["maelstrom", "--locked", "--offline", "--ui", "simple",
     "--features", process.env.FEATURES, "-i", "package.equals(kscript)"]]
]);
if (!args.has(tool)) throw Error("unknown component");
const env = { ...process.env, MAELSTROM_CLUSTER_COMMUNICATION_STRATEGY: "github",
  MAELSTROM_GITHUB_ACTIONS_TOKEN: process.env.ACTIONS_RUNTIME_TOKEN,
  MAELSTROM_GITHUB_ACTIONS_URL: process.env.ACTIONS_RESULTS_URL };
if (!env.MAELSTROM_GITHUB_ACTIONS_TOKEN || !env.MAELSTROM_GITHUB_ACTIONS_URL)
  throw Error("no artifact service");
const start = Date.now();
const worker = tool === "maelstrom-worker";
const result = spawnSync("/opt/ks-trial/" + tool, args.get(tool), { env, stdio: worker ? ["ignore", "inherit", "pipe"] : "inherit", encoding: "utf8", maxBuffer: 16000000 });
console.log(tool, "seconds", (Date.now() - start) / 1000, "exit", result.status);
if (result.error) throw result.error;
if (worker) process.stderr.write(result.stderr);
// Upstream workers report queue EOF on admin stop. Retain all other failures.
if (worker && result.status === 1 &&
    result.stderr.trimEnd().endsWith("Error: reading from broker github queue\n\nCaused by:\n    unexpected eof from github queue")) {
  console.log("Worker disconnected. Check broker and admin stop timestamps.");
} else {
  process.exitCode = result.status ?? 1;
}
