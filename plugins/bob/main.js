function serviceError(type, message, addition) {
  return {
    type: type || 'unknown',
    message: message || '未知错误',
    addition: addition
  };
}

function supportLanguages() {
  return ['auto', 'zh-Hans', 'zh-Hant', 'en', 'ja'];
}

function normalizeKoeEndpoint(raw) {
  var base = raw ? String(raw).trim() : '';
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

function netErrorText(err) {
  if (!err) return '未知网络错误';
  return (
    err.message ||
    err.localizedDescription ||
    err.localizedFailureReason ||
    (err.code !== undefined ? 'code ' + err.code : String(err))
  );
}

function tts(query, completion) {
  var text = query && query.text ? String(query.text) : '';
  if (!text.trim()) {
    completion({ error: serviceError('param', '待合成文本为空') });
    return;
  }

  var url = normalizeKoeEndpoint($option.endpoint);
  var customVoice = $option.customVoice ? String($option.customVoice).trim() : '';
  var voice = customVoice || ($option.voice && String($option.voice).trim()) || 'auto';
  var speedNum = parseFloat($option.speed ? String($option.speed).trim() : '');
  var speed = !isNaN(speedNum) && isFinite(speedNum)
    ? Math.min(1.6, Math.max(0.6, speedNum))
    : 1.0;

  var requestBody = {
    model: 'koe-auto',
    messages: [{ role: 'assistant', content: text }],
    audio: {
      format: 'wav',
      voice: voice
    },
    speed: speed,
    stream: false
  };

  $http.request({
    method: 'POST',
    url: url,
    header: {
      'Content-Type': 'application/json'
    },
    body: requestBody,
    timeout: 55,
    handler: function (resp) {
      try {
        if (resp && resp.error) {
          completion({
            error: serviceError(
              'network',
              '无法连接本地 Koe TTS Panel（请确认程序已启动，默认 127.0.0.1:18765）：' +
                netErrorText(resp.error),
              { rawData: resp.rawData }
            )
          });
          return;
        }

        var response = resp && resp.response ? resp.response : {};
        var status = response.statusCode || response.status || 200;
        var data = resp && resp.data;

        if (status < 200 || status >= 300) {
          var msg =
            (data && (data.message || (data.error && data.error.message))) ||
            'HTTP ' + status;
          completion({
            error: serviceError('network', 'Koe TTS 返回 HTTP ' + status + '：' + msg, {
              rawData: resp && resp.rawData
            })
          });
          return;
        }

        var choice = data && data.choices && data.choices[0];
        var base64 = choice && choice.message && choice.message.audio && choice.message.audio.data;
        if (!base64 || typeof base64 !== 'string') {
          completion({
            error: serviceError('api', 'Koe TTS 返回数据中未包含音频 Base64', {
              rawData: resp && resp.rawData
            })
          });
          return;
        }

        completion({
          result: {
            type: 'base64',
            value: base64,
            raw: data
          }
        });
      } catch (e) {
        completion({
          error: serviceError(
            'unknown',
            '解析 Koe TTS 结果时出错：' + (e && e.message ? e.message : String(e)),
            { rawData: resp && resp.rawData }
          )
        });
      }
    }
  });
}
