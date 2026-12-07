'use strict';

// Standalone updater-feed verification also works with the v3.3.7 source tree,
// so the mirror workflow can be installed before the new launcher is released.
const crypto = require('node:crypto');
const { verifyEnvelope: verifyComponents } = require('../desktop-app/component-hotfix');
const { isNewerVersion } = require('../desktop-app/update-service');

function decode(value, max) {
  if (typeof value !== 'string' || !/^[A-Za-z0-9+/]*={0,2}$/.test(value) || value.length > max * 2) throw new Error('组件签名格式无效。');
  const bytes = Buffer.from(value, 'base64');
  if (bytes.length > max || bytes.toString('base64').replace(/=+$/, '') !== value.replace(/=+$/, '')) throw new Error('组件签名格式无效。');
  return bytes;
}
function validAssetUrl(value) {
  try {
    const url = new URL(value);
    const prefix = '/chincika/lifeafter-graphics-launcher/releases/download/launcher-components/';
    return url.origin === 'https://github.com' && url.pathname.startsWith(prefix) &&
      /^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$/.test(url.pathname.slice(prefix.length)) &&
      !url.search && !url.hash && !url.username && !url.password;
  } catch { return false; }
}
function verifyHotfixEnvelope(envelope, publicKey, profile) {
  if (profile === 'components') return verifyComponents(envelope, publicKey);
  if (profile !== 'updater') throw new Error('组件通道无效。');
  const payload = decode(envelope?.payload, 256 * 1024);
  const signature = decode(envelope?.signature, 64);
  if (signature.length !== 64 || !crypto.verify(null, payload, publicKey, signature)) throw new Error('组件签名无效。');
  const feed = JSON.parse(payload.toString('utf8'));
  if (feed.kind !== 'lifeafter-updater-feed' || feed.schema !== 1 || !Number.isSafeInteger(feed.sequence) || feed.sequence < 1 ||
      !Array.isArray(feed.components) || feed.components.length !== 1) throw new Error('组件清单无效。');
  const component = feed.components[0];
  if (component?.id !== 'updater' || !Number.isSafeInteger(component.revision) || component.revision < 1 ||
      !/^\d+\.\d+\.\d+$/.test(component.minVersion || '') || !/^\d+\.\d+\.\d+$/.test(component.maxVersion || '') ||
      isNewerVersion(component.minVersion, component.maxVersion) || !['apply', 'disable'].includes(component.action) ||
      component.securityBuild !== undefined) throw new Error('组件版本信息无效。');
  if (component.action === 'disable') {
    if (component.files !== undefined && (!Array.isArray(component.files) || component.files.length)) throw new Error('停用组件不应包含文件。');
  } else {
    const item = Array.isArray(component.files) && component.files.length === 1 ? component.files[0] : null;
    if (item?.name !== 'update-service.js' || !/^[a-f0-9]{64}$/i.test(String(item.sha256 || '')) ||
        !Number.isSafeInteger(item.size) || item.size < 1 || item.size > 8 * 1024 * 1024 || !validAssetUrl(item.url)) {
      throw new Error('更新器组件清单无效。');
    }
  }
  return { feed, payloadHash: crypto.createHash('sha256').update(payload).digest('hex').toUpperCase() };
}

module.exports = { verifyHotfixEnvelope };
