'use strict';

const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');

// Smaller pieces finish within cross-border upload timeouts more reliably.
const DEFAULT_PART_SIZE = 7 * 1024 * 1024;

function splitInstaller(installer, destination, partSize = DEFAULT_PART_SIZE) {
  const source = path.resolve(installer);
  const output = path.resolve(destination);
  const name = path.basename(source);
  if (!/^LifeAfterLauncher-Setup-\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?\.exe$/i.test(name)) throw new Error('安装包名称无效。');
  if (!Number.isSafeInteger(partSize) || partSize < 1 || partSize > DEFAULT_PART_SIZE) throw new Error('分卷大小无效。');
  const stat = fs.statSync(source);
  if (!stat.isFile() || stat.size < 1) throw new Error('安装包不存在或为空。');
  const count = Math.ceil(stat.size / partSize);
  if (count > 999) throw new Error('分卷数量超过支持范围。');
  fs.mkdirSync(output, { recursive: true });
  const names = Array.from({ length: count }, (_, index) => `${name}.part${String(index + 1).padStart(3, '0')}`);
  const checksums = path.join(output, 'SHA256SUMS.txt');
  const partsIndex = path.join(output, 'PARTS.txt');
  if ([checksums, partsIndex, ...names.map(item => path.join(output, item))].some(file => fs.existsSync(file))) {
    throw new Error('输出文件已存在，不会覆盖。');
  }
  const hash = crypto.createHash('sha256');
  const buffer = Buffer.allocUnsafe(Math.min(partSize, 1024 * 1024));
  const input = fs.openSync(source, 'r');
  const parts = [];
  try {
    for (const partName of names) {
      const partPath = path.join(output, partName);
      const writer = fs.openSync(partPath, 'wx');
      let partBytes = 0;
      try {
        while (partBytes < partSize) {
          const read = fs.readSync(input, buffer, 0, Math.min(buffer.length, partSize - partBytes), null);
          if (!read) break;
          hash.update(buffer.subarray(0, read));
          let offset = 0;
          while (offset < read) {
            const written = fs.writeSync(writer, buffer, offset, read - offset);
            if (!written) throw new Error('分卷写入失败。');
            offset += written;
          }
          partBytes += read;
        }
      } finally { fs.closeSync(writer); }
      parts.push({ name: partName, size: partBytes });
    }
  } finally { fs.closeSync(input); }
  if (parts.reduce((total, part) => total + part.size, 0) !== stat.size) throw new Error('分卷后的总长度不匹配。');
  const digest = hash.digest('hex').toUpperCase();
  fs.writeFileSync(checksums, `${digest}  ${name}\n`, { flag: 'wx' });
  fs.writeFileSync(partsIndex, `${name} ${count} ${stat.size}\n`, { flag: 'wx' });
  return { name, size: stat.size, sha256: digest, parts, checksums, partsIndex };
}

if (require.main === module) {
  try {
    if (process.argv.length !== 4) throw new Error('用法：node split-installer.cjs <安装包.exe> <输出目录>');
    console.log(JSON.stringify(splitInstaller(process.argv[2], process.argv[3]), null, 2));
  } catch (error) { console.error(error?.message || String(error)); process.exitCode = 1; }
}

module.exports = { splitInstaller, DEFAULT_PART_SIZE };
