'use strict';

const GITHUB = 'https://github.com/chincika/lifeafter-graphics-launcher/releases/download';
const CNB = 'https://cnb.cool/chincika/lifeafter-graphics-launcher/-/releases/download';
const MIB = 1024 * 1024;
const labels = { github: 'GitHub', cnb: 'CNB 国内 CDN 加速', gitee: 'Gitee' };

function installer(source, version, size) {
  if (!/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(version)) throw Error('安装包版本无效');
  const name = 'LifeAfterLauncher-Setup-' + version + '.exe';
  const base = source === 'github' ? GITHUB : CNB;
  return { source, name, size, browser_download_url: base + '/v' + version + '/' + name };
}

async function sample(fetch, url) {
  const controller = new AbortController();
  const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(3000)]);
  const start = performance.now();
  const limit = MIB / 2;
  try {
    const response = await fetch(url, { signal, credentials: 'omit', cache: 'no-store',
      headers: { Range: 'bytes=0-' + (limit - 1) } });
    if (![200, 206].includes(response.status) || !response.body) return 0;
    let bytes = 0;
    for await (const chunk of response.body) {
      if (!bytes && (chunk[0] !== 77 || (chunk.length > 1 && chunk[1] !== 90))) return 0;
      bytes += chunk.length;
      if (bytes >= limit) return limit * 1000 / Math.max(1, performance.now() - start);
    }
    return 0;
  } catch { return 0; } finally { controller.abort(); }
}

function choose(country, github, cnb) {
  if (!github) return 'cnb';
  if (!cnb) return 'github';
  if (country === 'CN') return github >= MIB && github > cnb * 1.25 ? 'github' : 'cnb';
  return github >= MIB || github >= cnb ? 'github' : 'cnb';
}

class DownloadRouter {
  constructor(options) { Object.assign(this, options); }

  async country() {
    try {
      const res = await this.fetch('https://www.cloudflare.com/cdn-cgi/trace', {
        signal: AbortSignal.timeout(1800), credentials: 'omit', cache: 'no-store'
      });
      return res.ok ? (await res.text()).match(/^loc=([A-Z]{2})$/m)?.[1] : undefined;
    } catch { return undefined; }
  }

  async detect(source, version, force = false) {
    const key = source + version;
    if (!force && this.cache?.key === key && Date.now() - this.cache.time < 300000) return this.cache.result;
    if (this.pending?.key === key) return this.pending.promise;
    const promise = this.measure(source, version).then(result => {
      this.cache = { key, result, time: Date.now() };
      return result;
    });
    this.pending = { key, promise };
    try { return await promise; } finally { if (this.pending?.promise === promise) this.pending = null; }
  }

  async measure(source, version) {
    if (source === 'gitee') {
      try {
        const mirror = await this.getMirror();
        const speed = await sample(this.fetch, (mirror.parts?.[0] || mirror).browser_download_url);
        return { source, detail: speed ? '连接正常 · 仅使用 Gitee' : '测试未通过，请检查网络或更换下载源' };
      } catch { return { source, detail: '未能获取 Gitee 发行文件' }; }
    }
    const gh = installer('github', version).browser_download_url;
    const cn = installer('cnb', version).browser_download_url;
    if (source !== 'auto') {
      const speed = await sample(this.fetch, source === 'github' ? gh : cn);
      return { source, detail: speed ? '连接正常 · 仅使用 ' + labels[source] : '测试未通过，请检查网络或更换下载源' };
    }
    const [country, proxy, github, cnb] = await Promise.all([
      this.country(), Promise.race([this.proxy(gh).catch(() => ''), new Promise(r => setTimeout(() => r(''), 1800))]),
      sample(this.fetch, gh), sample(this.fetch, cn)
    ]);
    const region = country === 'CN' ? '中国大陆' : country ? '境外出口' : '地区未知';
    const path = !proxy ? '代理未知' : /^DIRECT\b/.test(proxy) ? 'GitHub 直连' : 'GitHub 使用系统代理';
    const selected = choose(country, github, cnb);
    const reason = !github && !cnb ? '测速未完成，优先尝试 CNB'
      : selected === 'github' ? (cnb ? 'GitHub 实测优先' : 'CNB 未响应') : 'CNB 不可用时尝试 Gitee';
    return { source: selected, detail: [region, path, reason].join(' · ') };
  }

  async download(service, asset, digest, version) {
    const cn = installer('cnb', version, asset.size);
    if (asset.preference === 'cnb') return service.downloadAsset(cn, digest, version);
    service.updateState({ phase: 'downloading', message: '正在选择下载源…', progress: 0 });
    const route = await this.detect('auto', version);
    service.updateState({ downloadRoute: route });
    const order = route.source === 'github' ? ['github', 'cnb', 'gitee'] : ['cnb', 'gitee', 'github'];
    const errors = [];
    for (const source of order) {
      try {
        const file = source === 'cnb' ? cn : source === asset.source ? asset :
          source === 'github' ? installer('github', version, asset.size) : await service.matchingMirror(digest, version);
        // A fast probe can be followed by a stalled sustained transfer.
        // Preserve the existing slow-link monitor on the first GitHub attempt.
        let result;
        if (source === 'github' && order[0] === 'github' && file.size >= 8 * MIB) {
          const attempt = await service.monitoredDownload(file, digest, version, [async () => cn]);
          result = attempt.result;
          if (attempt.faster && !result.ok) {
            const switched = await service.downloadAsset(cn, digest, version, { retrying: true });
            if (switched.ok) return switched;
            result = await service.downloadAsset(file, digest, version, { retrying: true });
            order.splice(1, 1);
          }
        } else {
          result = await service.downloadAsset(file, digest, version, { retrying: true });
        }
        if (result.ok) return result;
        errors.push(labels[source] + ' ' + result.error);
      } catch (error) { errors.push(labels[source] + ' ' + error.message); }
    }
    const error = errors.join('；');
    return { ok: false, error, state: service.updateState({ phase: 'error', message: '更新下载失败', error }) };
  }
}

module.exports = { DownloadRouter, installer, choose };
