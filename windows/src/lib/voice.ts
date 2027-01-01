import { daemonRpc, type WingmanTranscribeResponse } from "./ipc";

export type WingmanInputMode = "hands_free" | "push_to_talk" | "type_only";
export type WingmanSTTEngine = "cloud_whisper" | "local_whisper";

export interface AudioInputDevice {
  deviceId: string;
  label: string;
}

const TARGET_SAMPLE_RATE = 16000;
const PRE_ROLL_SAMPLES = Math.round(TARGET_SAMPLE_RATE * 0.25); // 250ms pre-roll
const MIN_SPEECH_SAMPLES = Math.round(TARGET_SAMPLE_RATE * 0.38); // reject short coughs/clicks
const HANGOVER_SECONDS = 1.25;

/** Rejects common Whisper ambient-noise / silence hallucination phrases. */
export function isAmbientHallucination(text: string): boolean {
  const clean = text.trim().toLowerCase().replace(/^[.,!?\-_\s]+|[.,!?\-_\s]+$/g, "");
  if (!clean) return true;
  if ((clean.startsWith("[") && clean.endsWith("]")) || (clean.startsWith("(") && clean.endsWith(")"))) {
    return true;
  }
  return new Set([
    "you",
    "bye",
    "bye bye",
    "goodbye",
    "thank you",
    "thanks",
    "thank you for watching",
    "thanks for watching",
    "please subscribe",
    "blank audio",
    "silence",
    "cough",
    "coughing",
    "music",
  ]).has(clean);
}

/** Converts Float32 PCM samples [-1, 1] to Int16 PCM. */
export function float32ToPcm16(samples: Float32Array): Int16Array {
  const out = new Int16Array(samples.length);
  for (let i = 0; i < samples.length; i++) {
    const s = Math.max(-1, Math.min(1, samples[i]));
    out[i] = Math.round(s * 32767);
  }
  return out;
}

/** Encodes mono 16-bit PCM samples into a RIFF/WAVE base64 payload for `wingman.transcribe`. */
export function encodeWavBase64(pcm16: Int16Array, sampleRate = TARGET_SAMPLE_RATE): string {
  const dataBytes = pcm16.byteLength;
  const buf = new ArrayBuffer(44 + dataBytes);
  const view = new DataView(buf);
  const writeStr = (offset: number, s: string) => {
    for (let i = 0; i < s.length; i++) view.setUint8(offset + i, s.charCodeAt(i));
  };
  writeStr(0, "RIFF");
  view.setUint32(4, 36 + dataBytes, true);
  writeStr(8, "WAVE");
  writeStr(12, "fmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true); // PCM
  view.setUint16(22, 1, true); // mono
  view.setUint32(24, sampleRate, true);
  view.setUint32(28, sampleRate * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  writeStr(36, "data");
  view.setUint32(40, dataBytes, true);
  new Uint8Array(buf, 44).set(new Uint8Array(pcm16.buffer, pcm16.byteOffset, dataBytes));

  const bytes = new Uint8Array(buf);
  let binary = "";
  for (let i = 0; i < bytes.length; i += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(binary);
}

/** Adaptive noise-floor threshold matching Soteria macOS VoiceDictationManager. */
export function computeAdaptiveVadThreshold(noiseFloorRms: number, sensitivity = 0.55): number {
  const s = Math.max(0, Math.min(1, sensitivity));
  const floor = Math.max(0.0005, Math.min(0.08, noiseFloorRms));
  const mult = 3.2 - s * 1.4;
  const margin = 0.012 - s * 0.006;
  return Math.max(0.007, Math.min(0.085, Math.max(floor * mult, floor + margin)));
}

/** Simple linear resampler from WebView WASAPI sample rate (typically 48 kHz) to 16 kHz mono. */
export function resampleTo16k(input: Float32Array, inputRate: number): Float32Array {
  if (inputRate === TARGET_SAMPLE_RATE || input.length === 0) return input;
  const ratio = inputRate / TARGET_SAMPLE_RATE;
  const outLen = Math.max(1, Math.floor(input.length / ratio));
  const out = new Float32Array(outLen);
  for (let i = 0; i < outLen; i++) {
    const pos = i * ratio;
    const idx = Math.floor(pos);
    const frac = pos - idx;
    const a = input[idx] ?? 0;
    const b = input[Math.min(idx + 1, input.length - 1)] ?? a;
    out[i] = a + (b - a) * frac;
  }
  return out;
}

export async function listAudioInputs(): Promise<AudioInputDevice[]> {
  if (!navigator.mediaDevices?.enumerateDevices) return [];
  const devices = await navigator.mediaDevices.enumerateDevices();
  return devices
    .filter((d) => d.kind === "audioinput")
    .map((d, i) => ({
      deviceId: d.deviceId,
      label: d.label || `Microphone ${i + 1}`,
    }));
}

export interface VoiceListenerCallbacks {
  onLevel: (level: number) => void;
  onSpeechState: (speaking: boolean) => void;
  onTranscript: (resp: WingmanTranscribeResponse) => void;
  onError: (message: string) => void;
}

/** Continuous WASAPI/WebView2 listener with adaptive VAD, 250ms pre-roll, and 1.65s endpointing. */
export class WindowsVoiceListener {
  private stream: MediaStream | null = null;
  private ctx: AudioContext | null = null;
  private processor: ScriptProcessorNode | null = null;
  private noiseFloor = 0.004;
  private inSpeech = false;
  private lastSpeechMs = 0;
  private preRoll: number[] = [];
  private activeSamples: number[] = [];
  private pttHeld = false;
  private muted = false;

  public endpointSilenceSeconds = 1.65;
  public sensitivity = 0.55;
  public engine: WingmanSTTEngine = "cloud_whisper";
  public endpointUrl = "";
  public model = "";
  public vocabulary = "";

  setMuted(muted: boolean) {
    this.muted = muted;
    if (muted) {
      this.inSpeech = false;
      this.activeSamples = [];
      this.preRoll = [];
    }
  }

  setPttHeld(held: boolean, cb: VoiceListenerCallbacks) {
    this.pttHeld = held;
    if (!held && this.activeSamples.length > 0) {
      const pcm = float32ToPcm16(new Float32Array(this.activeSamples));
      this.activeSamples = [];
      this.inSpeech = false;
      cb.onSpeechState(false);
      void this.flushToDaemon(pcm, cb);
    }
  }

  async start(deviceId: string | undefined, cb: VoiceListenerCallbacks): Promise<void> {
    this.stop();
    const audioConstraint: MediaTrackConstraints = {
      channelCount: 1,
      echoCancellation: true,
      noiseSuppression: true,
      autoGainControl: true,
      ...(deviceId ? { deviceId: { exact: deviceId } } : {}),
    };
    this.stream = await navigator.mediaDevices.getUserMedia({ audio: audioConstraint });
    this.ctx = new AudioContext();
    const source = this.ctx.createMediaStreamSource(this.stream);
    const processor = this.ctx.createScriptProcessor(2048, 1, 1);
    this.processor = processor;

    processor.onaudioprocess = (ev) => {
      if (this.muted || !this.ctx) {
        cb.onLevel(0);
        return;
      }
      const raw = ev.inputBuffer.getChannelData(0);
      const mono = resampleTo16k(raw, this.ctx.sampleRate);
      let sum = 0;
      for (let i = 0; i < mono.length; i++) sum += mono[i] * mono[i];
      const rms = Math.sqrt(sum / Math.max(1, mono.length));
      cb.onLevel(Math.min(1, rms * 14));

      const threshold = computeAdaptiveVadThreshold(this.noiseFloor, this.sensitivity);
      if (!this.inSpeech || rms < threshold * 1.15) {
        const alpha = rms < this.noiseFloor ? 0.08 : 0.025;
        this.noiseFloor = Math.max(0.0005, Math.min(0.08, this.noiseFloor * (1 - alpha) + rms * alpha));
      }

      const nowMs = performance.now();
      const active = this.pttHeld || rms >= threshold;
      if (active) {
        this.lastSpeechMs = nowMs;
        if (!this.inSpeech) {
          this.inSpeech = true;
          this.activeSamples.push(...this.preRoll);
          this.preRoll = [];
          cb.onSpeechState(true);
        }
        this.activeSamples.push(...mono);
        return;
      }

      if (this.inSpeech) {
        const silenceSec = (nowMs - this.lastSpeechMs) / 1000;
        const keepAlive = Math.max(HANGOVER_SECONDS, this.endpointSilenceSeconds);
        this.activeSamples.push(...mono);
        if (!this.pttHeld && silenceSec >= keepAlive) {
          const captured = new Float32Array(this.activeSamples);
          this.activeSamples = [];
          this.inSpeech = false;
          cb.onSpeechState(false);
          if (captured.length >= MIN_SPEECH_SAMPLES) {
            void this.flushToDaemon(float32ToPcm16(captured), cb);
          }
        }
      } else {
        this.preRoll.push(...mono);
        if (this.preRoll.length > PRE_ROLL_SAMPLES) {
          this.preRoll = this.preRoll.slice(this.preRoll.length - PRE_ROLL_SAMPLES);
        }
      }
    };

    source.connect(processor);
    processor.connect(this.ctx.destination);
  }

  private async flushToDaemon(pcm: Int16Array, cb: VoiceListenerCallbacks): Promise<void> {
    try {
      const audio_base64 = encodeWavBase64(pcm, TARGET_SAMPLE_RATE);
      const resp = await daemonRpc<WingmanTranscribeResponse>("wingman.transcribe", {
        audio_base64,
        format: "wav",
        engine: this.engine,
        endpoint: this.endpointUrl.trim() || undefined,
        model: this.model.trim() || undefined,
        prompt: this.vocabulary.trim() || undefined,
      });
      if (resp.ok && resp.text.trim() && !isAmbientHallucination(resp.text)) {
        cb.onTranscript(resp);
      } else if (!resp.ok && resp.message) {
        cb.onError(resp.message);
      }
    } catch (err) {
      cb.onError(err instanceof Error ? err.message : String(err));
    }
  }

  stop() {
    this.processor?.disconnect();
    this.processor = null;
    this.ctx?.close().catch(() => {});
    this.ctx = null;
    this.stream?.getTracks().forEach((t) => t.stop());
    this.stream = null;
    this.inSpeech = false;
    this.activeSamples = [];
    this.preRoll = [];
  }
}
