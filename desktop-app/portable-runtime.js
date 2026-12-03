const fs = require('node:fs');
const path = require('node:path');

// A single-file wrapper can launch the ordinary portable package from a
// temporary directory. Updates and login startup must still target the file
// the user actually opened, not that temporary copy.
function portableExecutablePath(env = process.env) {
  const outer = String(env.LIFEAFTER_OUTER_PORTABLE_FILE || '');
  if (outer && path.isAbsolute(outer) && path.extname(outer).toLowerCase() === '.exe') {
    try {
      if (fs.statSync(outer).isFile()) return path.resolve(outer);
    } catch { /* The original single-file launcher is no longer accessible. */ }
  }
  if (outer) return '';
  return String(env.PORTABLE_EXECUTABLE_FILE || '');
}

module.exports = { portableExecutablePath };
