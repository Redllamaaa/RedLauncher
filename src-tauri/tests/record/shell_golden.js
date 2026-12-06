// Records node-semver's `gt` (what electron-updater uses to decide "update available") into
// tests/fixtures/shell_golden.json. Run from the repo root: node src-tauri/tests/record/shell_golden.js
const semver = require("semver");
const vs = ["2.1.9", "2.1.10", "2.2.0", "3.0.0", "2.1.9-alpha.1", "2.1.9-alpha.2", "2.1.9-beta.1", "2.1.9-rc.1", "2.1.9-1", "2.1.9-alpha", "0.0.1"];
const out = [];
for (const a of vs) for (const b of vs) out.push({ a, b, gt: semver.gt(a, b) });
require("fs").writeFileSync(require("path").join(__dirname, "../fixtures/shell_golden.json"), JSON.stringify(out, null, 1));
console.log(out.length, "cases");
