const { spawn } = require("node:child_process");
const { createInterface } = require("node:readline");
const tool = process.env.INPUT_COMPONENT;
const smoke = process.env.SMOKE === 'yes';
const select = smoke ? "name.equals(native_loop::checked_ranges_preserve_values_limits_and_failure_locations)" : "package.equals(kscript)";
const args = new Map([
  ["maelstrom-broker", []],
  ["maelstrom-worker", ["--slots", "4", "--cache-size", "5GB", "-L", "debug"]],
  ["maelstrom-admin", ["stop"]],
  ["cargo-maelstrom", ["maelstrom", "--locked", "--offline", "--ui", "simple",
     "--features", process.env.FEATURES, "-i", select]]
]);
if (!args.has(tool)) throw Error("unknown component");
const env = { ...process.env, MAELSTROM_CLUSTER_COMMUNICATION_STRATEGY: "github",
  MAELSTROM_GITHUB_ACTIONS_TOKEN: process.env.ACTIONS_RUNTIME_TOKEN,
  MAELSTROM_GITHUB_ACTIONS_URL: process.env.ACTIONS_RESULTS_URL };
if (!env.MAELSTROM_GITHUB_ACTIONS_TOKEN || !env.MAELSTROM_GITHUB_ACTIONS_URL)
  throw Error("no artifact service");
const start = Date.now();
const elapsed = () => ((Date.now()-start)/1000).toFixed(1);
const worker = tool === "maelstrom-worker";
const client = tool === "cargo-maelstrom";
const child = spawn("/opt/ks-trial/" + tool, args.get(tool), {env, stdio:["ignore","pipe","pipe"]});
let fetched=0, requested=0, started=0, finished=0, failed=0, tail="";
const update = () => console.log("elapsed",elapsed(),"seconds",worker ?
  "artifacts received " + fetched + "/" + requested + ", tests started " + started :
  "test results " + finished + ", failed " + failed);
const timer = worker || client ? setInterval(update, 15000) : null;
for (const stream of [child.stdout, child.stderr]) {
  createInterface({input:stream}).on("line", line => {
    if (worker) {
      // Only expose aggregate timing. Never emit a debug job spec or transport URL.
      if (line.includes("artifact fetcher request enqueued") && ++requested===1)
        console.log("First artifact requested at",elapsed());
      if (line.includes("artifact fetcher request completed")) fetched++;
      if (line.includes("starting job") && ++started===1)
        console.log("First test started at",elapsed());
      if (stream===child.stderr) tail=(tail+"\n"+line).slice(-512);
      if (/^(Error: |Caused by:|    unexpected eof from github queue)/.test(line)) console.error(line);
    } else {
      if (client && /\.(OK|FAIL|ERR|TIMEOUT)\s/.test(line)) {
        if (++finished===1) console.log("First result at",elapsed());
        if (!line.includes(".OK ")) failed++;
      }
      console.log(line);
    }
  });
}
child.on("close", code => {
  clearInterval(timer);
  if (client || worker) update();
  console.log(tool,"seconds",elapsed(),"exit",code);
  // An admin stop ends worker queues with EOF. Check against admin time separately.
  if (worker && code===1 && started>0 &&
      tail.trimEnd().endsWith("Error: reading from broker github queue\n\nCaused by:\n    unexpected eof from github queue")) {
    console.log("Worker queue closed after processing jobs");
  } else if (client && !code && (smoke ? finished!==1 : finished===0)) {
    console.error("Unexpected number of test results");
    process.exitCode=1;
  } else process.exitCode=code ?? 1;
});
