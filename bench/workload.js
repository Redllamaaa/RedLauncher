// Workload for `rust-anything go`: the hot classpath-trimming helper.
const { trimClasspathEntries } = require("../app/assets/js/launcherutil/index.js");

const classpath = [];
for (let i = 0; i < 400; i++) {
  classpath.push(`/libs/org/example/lib${i}/1.${i}/lib${i}-1.${i}.jar${i % 4 === 0 ? ":extra" : ""}`);
}

let total = 0;
for (let round = 0; round < 100000; round++) {
  total += trimClasspathEntries(classpath).length;
}
console.log(total);
