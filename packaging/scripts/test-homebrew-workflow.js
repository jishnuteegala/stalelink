const fs = require("node:fs");
const YAML = require("yaml");

const [workflowPath] = process.argv.slice(2);
if (!workflowPath) {
  throw new Error("usage: test-homebrew-workflow.js <publish-homebrew.yml>");
}

function fail(message) {
  throw new Error(`publish-homebrew.yml must keep the exact audited publish-step shape: ${message}`);
}

function plainObject(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function exactKeys(value, keys) {
  if (!plainObject(value)) return false;
  const actual = Object.keys(value).sort();
  return actual.length === keys.length && actual.every((key, index) => key === keys[index]);
}

const text = fs.readFileSync(workflowPath, "utf8").replace(/\r\n/g, "\n");
if (/[\r\u0085\u2028\u2029]/.test(text)) {
  fail("LF or CRLF line endings");
}

let workflow;
try {
  workflow = YAML.parse(text);
} catch (error) {
  fail(`valid YAML (${error.message})`);
}

const steps = workflow?.jobs?.publish?.steps;
if (!Array.isArray(steps) || steps.length !== 2) {
  fail("exactly two publish steps: workflow checkout, then the publish script");
}
const [checkout, publish] = steps;
if (!exactKeys(checkout, ["uses", "with"])) {
  fail("an unconditional workflow-ref checkout without extra step keys");
}
if (typeof checkout.uses !== "string" || !/^actions\/checkout@[0-9a-f]{40}$/.test(checkout.uses)) {
  fail("a pinned actions/checkout SHA");
}
if (!exactKeys(checkout.with, ["persist-credentials"]) || checkout.with["persist-credentials"] !== false) {
  fail("credential persistence disabled and no checkout ref override or extra option");
}
if (!exactKeys(publish, ["name", "run"])) {
  fail("the publish step as a single script invocation");
}
if (publish.name !== "Push cargo-dist-generated formula" || publish.run !== "bash packaging/scripts/publish-homebrew.sh") {
  fail("the packaging/scripts/publish-homebrew.sh invocation");
}
