// Dependency-free helper (no Electron), so it can be tested and ported in isolation.

/** Trim each classpath entry to end at its first ".jar". Returns a new array. */
function trimClasspathEntries(list) {
  const ext = ".jar";
  return list.map((entry) => {
    const i = entry.indexOf(ext);
    return i > -1 && i !== entry.length - ext.length
      ? entry.substring(0, i + ext.length)
      : entry;
  });
}

module.exports = { trimClasspathEntries };
