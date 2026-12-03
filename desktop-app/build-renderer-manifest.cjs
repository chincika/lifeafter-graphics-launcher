'use strict';
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const root = path.join(__dirname, 'renderer');
const files = [];
function visit(dir, prefix = '') {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    if (entry.name === '.hallmark') continue;
    const name = prefix ? `${prefix}/${entry.name}` : entry.name;
    const full = path.join(dir, entry.name);
    if (entry.isSymbolicLink()) throw new Error(`Renderer asset is a link: ${name}`);
    if (entry.isDirectory()) visit(full, name);
    else if (entry.isFile()) files.push({ name, sha256: crypto.createHash('sha256').update(fs.readFileSync(full)).digest('hex').toUpperCase() });
    else throw new Error(`Unsupported renderer asset: ${name}`);
  }
}
visit(root);
fs.writeFileSync(path.join(__dirname, 'renderer-assets-manifest.json'), `${JSON.stringify({ assets: files }, null, 2)}\n`);
console.log(`Renderer manifest contains ${files.length} files.`);
