function normalizeKoeEndpoint(raw) {
  let base = String(raw || '').trim();
  if (!base) return 'http://127.0.0.1:18765/v1/chat/completions';
  if (!/^https?:\/\//i.test(base)) {
    base = 'http://' + base;
  }
  base = base.replace(/\/+$/, '');
  if (/\/v1\/chat\/completions$/i.test(base)) {
    return base;
  }
  if (/\/v1$/i.test(base)) {
    return base + '/chat/completions';
  }
  return base + '/v1/chat/completions';
}

async function tts(text, lang, options = {}) {
  const { config = {}, utils = {} } = options;
  const { http } = utils;
  const { fetch, Body } = http;

  if (!text || !String(text).trim()) {
    throw new Error('没有可朗读的文本');
  }

  const endpoint = normalizeKoeEndpoint(config.endpoint);
  const customVoice = String(config.customVoice || '').trim();
  const voice = customVoice || String(config.voice || '').trim() || 'auto';
  const parsedSpeed = parseFloat(String(config.speed || '').trim());
  const speed = Number.isFinite(parsedSpeed)
    ? Math.min(1.6, Math.max(0.6, parsedSpeed))
    : 1.0;

  const payload = {
    model: 'koe-auto',
    messages: [{ role: 'assistant', content: String(text) }],
    audio: {
      format: 'wav',
      voice: voice
    },
    speed: speed,
    stream: false
  };

  let res;
  try {
    res = await fetch(endpoint, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json'
      },
      body: Body.json(payload),
      responseType: 1
    });
  } catch (e) {
    throw new Error(
      '无法连接本地 Koe TTS Panel（请确认程序已启动，默认地址 http://127.0.0.1:18765）：' +
        (e && e.message ? e.message : String(e))
    );
  }

  if (!res.ok) {
    const msg =
      res.data && res.data.error && res.data.error.message
        ? res.data.error.message
        : JSON.stringify(res.data);
    throw 'Koe TTS 返回 HTTP ' + res.status + '：' + msg;
  }

  const data = res.data;
  const b64 =
    data &&
    data.choices &&
    data.choices[0] &&
    data.choices[0].message &&
    data.choices[0].message.audio &&
    data.choices[0].message.audio.data;
  if (!b64) {
    throw 'Koe TTS 返回中未包含音频数据：' + JSON.stringify(data);
  }

  const CryptoJS = utils && utils.CryptoJS;
  if (CryptoJS && CryptoJS.enc && CryptoJS.enc.Base64) {
    const wa = CryptoJS.enc.Base64.parse(b64);
    const audio = new Uint8Array(wa.sigBytes);
    for (let i = 0; i < wa.sigBytes; i++) {
      audio[i] = (wa.words[i >>> 2] >>> (24 - (i % 4) * 8)) & 0xff;
    }
    return audio;
  }
  if (typeof atob === 'function') {
    const bin = atob(b64);
    const audio = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) {
      audio[i] = bin.charCodeAt(i);
    }
    return audio;
  }
  throw '当前 Pot 插件运行环境无法解码 Base64 音频';
}
