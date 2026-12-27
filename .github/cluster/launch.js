const { spawnSync } = require("node:child_process");
const tool = process.env.INPUT_COMPONENT;
const args = new Map([
  ["maelstrom-broker", []],
  ["maelstrom-worker", ["--slots", "4"]],
  ["maelstrom-admin", ["stop"]],
  ["cargo-maelstrom", ["maelstrom", "--locked", "--offline", "--ui", "simple",
     "--features", process.env.FEATURES]]
]);
if (!args.has(tool)) throw Error("unknown component");
const env = { ...process.env, MAELSTROM_CLUSTER_COMMUNICATION_STRATEGY: "github",
  MAELSTROM_GITHUB_ACTIONS_TOKEN: process.env.ACTIONS_RUNTIME_TOKEN,
  MAELSTROM_GITHUB_ACTIONS_URL: process.env.ACTIONS_RESULTS_URL };
if (!env.MAELSTROM_GITHUB_ACTIONS_TOKEN || !env.MAELSTROM_GITHUB_ACTIONS_URL)
  throw Error("no artifact service");
const start = Date.now();
const result = spawnSync("/opt/ks-trial/" + tool, args.get(tool), { env, stdio: "inherit" });
console.log(tool, "seconds", (Date.now() - start) / 1000, "exit", result.status);
if (result.error) throw result.error;
process.exitCode = result.status ?? 1;
