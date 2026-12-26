'use strict';
// Local/offline publisher. The private key is never included in application packages.
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const trustedKey = require('./component-public-key');
const { verifyEnvelope } = require('./component-hotfix');

function createEnvelope(payload, privatePem, expectedPublicKey, profile = 'components') {
  const key = crypto.createPrivateKey(privatePem);
  const actual = crypto.createPublicKey(key).export({ type: 'spki', format: 'der' });
  const expected = crypto.createPublicKey(expectedPublicKey).export({ type: 'spki', format: 'der' });
  if (!actual.equals(expected)) throw new Error('签名私钥与启动器内置的组件公钥不匹配。');
  const bytes = Buffer.isBuffer(payload) ? payload : Buffer.from(payload);
  const envelope = { payload: bytes.toString('base64'), signature: crypto.sign(null, bytes, key).toString('base64') };
  verifyEnvelope(envelope, expectedPublicKey, profile);
  return envelope;
}

function main() {
  const [draftPath, keyPath, assetsDir, outputPath, profile = 'components'] = process.argv.slice(2);
  if (!draftPath || !keyPath || !assetsDir || !outputPath) throw new Error('用法：node component-publisher.cjs 清单.json 私钥.pem 资产目录 输出.json [components|updater]');
  const payload = fs.readFileSync(draftPath);
  const envelope = createEnvelope(payload, fs.readFileSync(keyPath), trustedKey, profile);
  const feed = verifyEnvelope(envelope, trustedKey, profile).feed;
  if (feed.announcement) console.log('随附热更新公告：'+feed.announcement.title);
  for (const component of feed.components) for (const item of component.files || []) {
    const name = new URL(item.url).pathname.split('/').pop();
    const file = path.join(path.resolve(assetsDir), name);
    const stat = fs.lstatSync(file);
    if (!stat.isFile() || stat.isSymbolicLink() || stat.size !== item.size ||
        crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex').toUpperCase() !== item.sha256.toUpperCase()) {
      throw new Error(`组件资产不匹配：${name}`);
    }
  }
  fs.writeFileSync(outputPath, `${JSON.stringify(envelope, null, 2)}\n`, { flag: 'wx' });
  console.log(`已签署组件清单，序号 ${feed.sequence}；尚未上传。`);
}
if (require.main === module) {
  try { main(); } catch (error) { console.error(error.message); process.exitCode = 1; }
}
module.exports = { createEnvelope };
