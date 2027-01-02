const fs = require("node:fs");

const lines = fs.readFileSync(".github/workflows/release.yml", "utf8").split(/\r?\n/);

function findIndentedBlock(allLines, startIndex, minIndent) {
  const block = [];
  for (let i = startIndex; i < allLines.length; i += 1) {
    const line = allLines[i];
    if (line.length === 0) {
      break;
    }
    const indent = line.length - line.replace(/^[ \t]+/, "").length;
    if (indent < minIndent) {
      break;
    }
    block.push(line);
  }
  return block;
}

const dispatchIndex = lines.findIndex((line) => line.trim() === "workflow_dispatch:");
if (dispatchIndex === -1) {
  throw new Error("release.yml must declare a workflow_dispatch tag input");
}
const dispatchIndent = lines[dispatchIndex].length - lines[dispatchIndex].trimStart().length;
let tagIndex = -1;
for (let i = dispatchIndex + 1; i < lines.length; i += 1) {
  const line = lines[i];
  if (line.trim() === "") {
    break;
  }
  const indent = line.length - line.trimStart().length;
  if (indent <= dispatchIndent) {
    break;
  }
  if (line.trim() === "tag:") {
    tagIndex = i;
    break;
  }
}
if (tagIndex === -1) {
  throw new Error("release.yml must declare a workflow_dispatch tag input");
}
const tagIndent = lines[tagIndex].length - lines[tagIndex].trimStart().length;
const tagBlock = findIndentedBlock(lines, tagIndex + 1, tagIndent + 1);
if (tagBlock.length === 0) {
  throw new Error("release.yml must declare a workflow_dispatch tag input");
}
const hasRequiredTrue = tagBlock.some((line) => /^\s*required:\s*true\s*$/.test(line));
const hasTypeString = tagBlock.some((line) => /^\s*type:\s*string\s*$/.test(line));
if (!hasRequiredTrue || !hasTypeString) {
  throw new Error(
    "release.yml must accept a required string tag through workflow_dispatch",
  );
}

const planIndex = lines.findIndex((line) => line === "  plan:");
if (planIndex === -1) {
  throw new Error("release.yml plan job must declare outputs");
}
let outputsIndex = -1;
for (let i = planIndex + 1; i < lines.length; i += 1) {
  const line = lines[i];
  if (line.length > 0 && !line.startsWith("   ")) {
    break;
  }
  if (line === "    outputs:") {
    outputsIndex = i;
    break;
  }
}
if (outputsIndex === -1) {
  throw new Error("release.yml plan job must declare outputs");
}
const planOutputLines = findIndentedBlock(lines, outputsIndex + 1, 6);
if (planOutputLines.length === 0) {
  throw new Error("release.yml plan job must declare outputs");
}
for (const key of ["tag", "tag-flag", "publishing"]) {
  const line = planOutputLines.find((l) => l.trim().startsWith(`${key}:`));
  if (!line || !line.includes("inputs.tag")) {
    throw new Error(
      `release.yml plan output ${key} does not use the dispatched tag`,
    );
  }
}
