/// Standard output sample rate shared by both `mili-tts` and `chibi-tts`.
pub const SAMPLE_RATE: u32 = 24_000;
pub const PEAK_LIMIT: f32 = 0.99;

/// Verifies all samples are finite and scales down smoothly only if peak exceeds `PEAK_LIMIT`.
pub fn limit_peak(audio: &mut [f32]) -> Result<(), String> {
    let mut loudest = 0.0f32;
    for &sample in audio.iter() {
        if !sample.is_finite() {
            return Err("synthesized audio contained a non-finite sample".to_string());
        }
        let abs = sample.abs();
        if abs > loudest {
            loudest = abs;
        }
    }
    if loudest > PEAK_LIMIT {
        let scale = PEAK_LIMIT / loudest;
        for sample in audio.iter_mut() {
            *sample *= scale;
        }
    }
    Ok(())
}

/// Converts normalized `[-1.0, 1.0]` f32 mono samples to little-endian 16-bit signed PCM bytes.
pub fn f32_to_pcm16_le(samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for &s in samples {
        let clamped = s.clamp(-1.0, 1.0);
        let q = (clamped * 32767.0).round() as i16;
        out.extend_from_slice(&q.to_le_bytes());
    }
    out
}

/// Wraps raw 16-bit mono little-endian PCM bytes in a canonical 44-byte RIFF/WAVE header.
pub fn encode_wav_from_pcm16(pcm: &[u8], sample_rate: u32) -> Vec<u8> {
    let num_channels: u16 = 1;
    let bits_per_sample: u16 = 16;
    let byte_rate: u32 = sample_rate * (num_channels as u32) * (bits_per_sample as u32 / 8);
    let block_align: u16 = num_channels * (bits_per_sample / 8);
    let data_len = pcm.len() as u32;
    let riff_size = 36u32.saturating_add(data_len);

    let mut buf = Vec::with_capacity(44 + pcm.len());
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&riff_size.to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&num_channels.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&block_align.to_le_bytes());
    buf.extend_from_slice(&bits_per_sample.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_len.to_le_bytes());
    buf.extend_from_slice(pcm);
    buf
}

pub fn encode_wav_from_f32(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let pcm = f32_to_pcm16_le(samples);
    encode_wav_from_pcm16(&pcm, sample_rate)
}

/// Encodes normalized mono `[-1.0, 1.0]` f32 samples into an MPEG-1/2 Layer III (MP3) byte stream
/// using pure-Rust `rusty_mp3` (96 kbps CBR mono at 24 kHz, ~4x smaller than 16-bit WAV).
pub fn encode_mp3_from_f32(samples: &[f32], sample_rate: u32) -> Result<Vec<u8>, String> {
    if samples.is_empty() {
        return Err("cannot encode empty audio to MP3".to_string());
    }
    let mut encoder = rusty_mp3::Mp3Encoder::new(rusty_mp3::Mp3EncoderConfig {
        bitrate_kbps: 96,
        vbr_quality: None,
    });
    encoder
        .push_pcm_f32(samples, 1, sample_rate)
        .map_err(|e| format!("MP3 encode failed: {e:?}"))?;
    encoder.finish();
    let mut mp3 = Vec::new();
    while let Ok(packet) = encoder.next_packet() {
        mp3.extend_from_slice(&packet);
    }
    if mp3.is_empty() {
        return Err("MP3 encoder produced zero bytes".to_string());
    }
    Ok(mp3)
}

/// Encodes normalized mono `[-1.0, 1.0]` f32 samples into an RFC 7845 Ogg Opus (`.opus`)
/// byte stream using pure-Rust `opus-pure` (32 kbps speech mono at 24 kHz, ~12x smaller than WAV).
pub fn encode_opus_from_f32(samples: &[f32], sample_rate: u32) -> Result<Vec<u8>, String> {
    if samples.is_empty() {
        return Err("cannot encode empty audio to Opus".to_string());
    }
    let mut encoder =
        opus_pure::OpusEncoder::new(sample_rate as i32, 1, opus_pure::Application::Voip)
            .map_err(|e| format!("Opus encoder init failed: {e}"))?;
    encoder.bitrate_bps = 32_000;
    let opus = encoder
        .encode_ogg(samples, Vec::new())
        .map_err(|e| format!("Opus encode failed: {e}"))?;
    if opus.is_empty() {
        return Err("Opus encoder produced zero bytes".to_string());
    }
    Ok(opus)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opus_encoder_produces_compact_decodable_ogg_at_24khz() {
        let len = (SAMPLE_RATE as usize) / 2; // 0.5 s
        let pcm: Vec<f32> = (0..len)
            .map(|i| 0.4 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / SAMPLE_RATE as f32).sin())
            .collect();
        let wav = encode_wav_from_f32(&pcm, SAMPLE_RATE);
        let opus = encode_opus_from_f32(&pcm, SAMPLE_RATE).expect("encode 24 kHz mono Opus");
        assert!(opus.starts_with(b"OggS"), "Opus output must be Ogg-encapsulated");
        assert!(
            opus.len() < wav.len() / 5,
            "expected Opus ({}) to be much smaller than WAV ({})",
            opus.len(),
            wav.len()
        );

        let mut reader = opus_pure::OggOpusReader::new_strict(&opus[..]).expect("read Ogg Opus");
        let head = reader.head().clone();
        assert_eq!(head.channel_count, 1);
        let mut decoder = head.decoder(SAMPLE_RATE as i32).expect("create decoder");
        let mut trim = opus_pure::Trim::new(&head, SAMPLE_RATE as i32, 1).expect("create trim");
        let mut block = vec![0.0f32; opus_pure::MAX_PACKET_SAMPLES];
        let mut decoded = Vec::new();
        for pkt in reader.packets() {
            let pkt = pkt.expect("read packet");
            let n = decoder
                .decode(&pkt.data, opus_pure::MAX_PACKET_SAMPLES, &mut block)
                .expect("decode packet");
            decoded.extend_from_slice(trim.keep(&pkt, &block[..n]));
        }
        assert_eq!(decoded.len(), len);
    }

    #[test]
    fn mp3_encoder_produces_compact_decodable_mpeg2_at_24khz() {
        let len = (SAMPLE_RATE as usize) / 2; // 0.5 s
        let pcm: Vec<f32> = (0..len)
            .map(|i| 0.4 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / SAMPLE_RATE as f32).sin())
            .collect();
        let wav = encode_wav_from_f32(&pcm, SAMPLE_RATE);
        let mp3 = encode_mp3_from_f32(&pcm, SAMPLE_RATE).expect("encode 24 kHz mono MP3");
        assert!(!mp3.is_empty());
        assert!(
            mp3.len() < wav.len() / 2,
            "expected MP3 ({}) to be much smaller than WAV ({})",
            mp3.len(),
            wav.len()
        );

        let mut decoder = rusty_mp3::Mp3Decoder::new();
        decoder.push(&mp3);
        decoder.flush();
        let mut decoded_frames = 0usize;
        while let Ok(frame) = decoder.next_frame() {
            assert_eq!(frame.sample_rate, SAMPLE_RATE);
            assert_eq!(frame.channels, 1);
            decoded_frames += 1;
        }
        assert!(decoded_frames > 0, "decoded MP3 must yield at least one frame");
    }
}
