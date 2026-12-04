import { createHash } from "node:crypto";
import { mkdir, readFile, rename, writeFile } from "node:fs/promises";
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { AutoTokenizer, env, RawAudio, StyleTextToSpeech2Model } from "@huggingface/transformers";
import { KokoroTTS } from "kokoro-js";

env.allowRemoteModels = false;
env.allowLocalModels = true;
env.useFSCache = false;

const model = fileURLToPath(new URL("model", import.meta.url));
const voice = "bf_emma";
const options = { voice, speed: 1.12 };
const playback = `
$ErrorActionPreference = 'Stop'
while ($null -ne ($line = [Console]::ReadLine())) {
  try {
    $audio = [IO.MemoryStream]::new([Convert]::FromBase64String($line))
    $player = [System.Media.SoundPlayer]::new($audio)
    try {
      $player.Load()
      [Console]::WriteLine('START')
      $player.PlaySync()
      [Console]::WriteLine('DONE')
    } finally {
      $player.Dispose()
      $audio.Dispose()
    }
  } catch {
    [Console]::WriteLine('ERROR ' + $_.Exception.Message.Replace([char]10, ' ').Replace([char]13, ' '))
  }
}
`;

let player;
let activePlayback;

function startPlayer() {
  const powershell = `${process.env.SystemRoot}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe`;
  const child = spawn(powershell, ["-NoProfile", "-NonInteractive", "-Command", playback], {
    windowsHide: true,
    stdio: ["pipe", "pipe", "pipe"],
  });
  player = child;

  const output = createInterface({ input: child.stdout });
  output.on("line", (line) => {
    const active = activePlayback;
    if (!active || active.child !== child) return;
    if (line === "START") active.onStart();
    else if (line === "DONE") active.finish();
    else if (line.startsWith("ERROR ")) active.finish(new Error(line.slice(6)));
  });

  child.stderr.on("data", (chunk) => console.error(`Kokoro playback: ${chunk.toString().trim()}`));
  const failed = (error) => {
    if (player === child) player = undefined;
    if (activePlayback?.child === child) activePlayback.finish(error);
  };
  child.on("error", failed);
  child.stdin.on("error", (error) => { failed(error); child.kill(); });
  child.on("close", (code) => failed(new Error(`audio player exited with code ${code}`)));
  return child;
}

async function play(wav, onStart) {
  const child = player ?? startPlayer();
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      child.kill();
      activePlayback?.finish(new Error("audio playback timed out"));
    }, 6500);
    activePlayback = {
      child,
      onStart,
      finish(error) {
        clearTimeout(timer);
        activePlayback = undefined;
        if (error) reject(error);
        else resolve();
      },
    };
    child.stdin.write(Buffer.from(wav).toString("base64") + "\n");
  });
}

const cache = new URL("cache/", import.meta.url);
const tails = new Map([
  [null, "needs help."],
  ["top", "needs help, top."],
  ["mid", "needs help, mid."],
  ["bottom", "needs help, bottom."],
  ["base", "needs help, base."],
  ["enemy base", "needs help, enemy base."],
]);

function segmentFile(text) {
  const key = createHash("sha256").update(`emma-q8-1.12-v1:${text}`).digest("hex");
  return new URL(`${key}.pcm`, cache);
}

function trimSilence(samples) {
  let start = samples.findIndex((sample) => Math.abs(sample) > 0.006);
  let end = samples.findLastIndex((sample) => Math.abs(sample) > 0.006);
  if (start < 0) return samples;
  start = Math.max(0, start - 400);
  end = Math.min(samples.length, end + 401);
  return samples.slice(start, end);
}

function joinSegments(name, tail) {
  const gap = 1200; // 50 ms at 24 kHz.
  const samples = new Float32Array(name.length + gap + tail.length);
  samples.set(name);
  samples.set(tail, name.length + gap);
  return new RawAudio(samples, 24_000);
}

async function main() {
  const prepare = process.argv.includes("--prepare");
  const check = process.argv.includes("--check");
  if (!prepare && !check) startPlayer();
  const input = prepare || check ? null : createInterface({ input: process.stdin, crlfDelay: Infinity });
  const cues = input?.[Symbol.asyncIterator]();
  const [network, tokenizer] = await Promise.all([
    StyleTextToSpeech2Model.from_pretrained(model, {
      dtype: "q8", device: "cpu", session_options: { intraOpNumThreads: 2 },
    }),
    AutoTokenizer.from_pretrained(model),
  ]);
  const tts = new KokoroTTS(network, tokenizer);
  if (check) {
    const phrase = process.argv[process.argv.indexOf("--check") + 1] ?? "Juggernaut needs help, bottom.";
    if (!phrase.trim() || phrase.length > 180) throw new Error("Invalid Emma check phrase");
    const audio = await tts.generate(phrase, options);
    const samples = audio.audio;
    if (samples.length < 12000 || !samples.every(Number.isFinite) || !samples.some(x => Math.abs(x) > 0.02)) {
      throw new Error("Emma returned invalid or silent samples");
    }
    const hash = createHash("sha256").update(Buffer.from(audio.toWav())).digest("hex");
    console.log(`Kokoro Emma (${voice}) synthesized ${samples.length} offline samples. WAV SHA256 ${hash}`);
    return;
  }
  const segments = new Map();

  async function readSegment(text) {
    try {
      const bytes = await readFile(segmentFile(text));
      if (bytes.length === 0 || bytes.length > 1_920_000 || bytes.length % 4 !== 0) return null;
      return new Float32Array(Uint8Array.from(bytes).buffer);
    } catch (error) {
      if (error.code === "ENOENT") return null;
      throw error;
    }
  }

  async function segment(text) {
    if (segments.has(text)) return segments.get(text);
    let samples = await readSegment(text);
    if (!samples) {
      samples = trimSilence((await tts.generate(text, options)).audio);
      if (prepare) {
        const path = segmentFile(text);
        const partial = new URL(`${path.href}.${process.pid}.part`);
        await writeFile(partial, Buffer.from(samples.buffer, samples.byteOffset, samples.byteLength));
        await rename(partial, path);
      }
    }
    if (segments.size >= 192) segments.delete(segments.keys().next().value);
    segments.set(text, samples);
    return samples;
  }

  const customSegments = prepare ? process.argv.slice(process.argv.indexOf("--prepare") + 1) : [];
  const defaultSegments = [...tails.values(), "Teammate", "Faceless Void", "Lina",
    ...customSegments.filter((text) => text.length > 0 && text.length <= 180)];
  if (prepare) {
    await mkdir(cache, { recursive: true });
    for (const text of defaultSegments) await segment(text);
    console.log("Kokoro Emma help audio prepared");
    return;
  }

  for (const text of defaultSegments) {
    const samples = await readSegment(text);
    if (samples) segments.set(text, samples);
  }
  console.log("Kokoro Emma ready (offline)");

  const warm = new Set(defaultSegments.filter((text) => !segments.has(text)));
  let request;
  let playing;
  let activeCue;
  let latestCoach;
  let warming;
  let closed = false;

  async function playCue(cue) {
    if (Date.now() >= cue.expires || (cue.coach && latestCoach !== cue)) return;
    let audio;
    let text;
    if (typeof cue.hero === "string" && cue.hero.length <= 80 && tails.has(cue.area)) {
      const tail = tails.get(cue.area);
      const name = await segment(cue.hero);
      audio = joinSegments(name, await segment(tail));
      text = `${cue.hero} ${tail}`;
    } else if (typeof cue.text === "string" && cue.text.length <= 180) {
      audio = new RawAudio(await segment(cue.text), 24_000);
      text = cue.text;
    } else {
      return;
    }
    if (Date.now() >= cue.expires || (cue.coach && latestCoach !== cue)) return;
    await play(audio.toWav(), () => {
      console.log(`Kokoro Emma started (${Date.now() - cue.queued} ms): ${text}`);
    });
    console.log(`Kokoro Emma played: ${text}`);
  }

  function next() {
    if (playing) return;
    if (request) {
      // Cached cues can play while a different name is being prepared.
      const ready = segments.has(request.text) ||
        (segments.has(request.hero) && segments.has(tails.get(request.area)));
      if (warming && !ready) return;
      const cue = request;
      request = undefined;
      activeCue = cue;
      playing = playCue(cue)
        .catch((error) => {
          if (!cue.coach || latestCoach === cue) console.error(`Kokoro cue failed: ${error.message}`);
        })
        .finally(() => { activeCue = undefined; playing = undefined; next(); });
    } else if (!closed && !warming && warm.size > 0) {
      const text = warm.values().next().value;
      warm.delete(text);
      warming = segment(text)
        .catch((error) => console.error(`Kokoro cache warmup failed: ${error.message}`))
        .finally(() => { warming = undefined; next(); });
    }
  }

  for await (const line of cues) {
    try {
      const cue = JSON.parse(line);
      if (cue.cancelCoach === true) {
        latestCoach = undefined;
        if (request?.coach) request = undefined;
        if (activeCue?.coach && activePlayback) activePlayback.child.kill();
      } else if (Array.isArray(cue.prime)) {
        for (const hero of cue.prime) {
          if (typeof hero === "string" && hero.length <= 180 && !segments.has(hero) && warm.size < 64) {
            warm.add(hero);
          }
        }
      } else if (Number.isFinite(cue.expires) && Number.isFinite(cue.queued)) {
        if (cue.coach === true) {
          latestCoach = cue;
          if (activeCue?.coach && activePlayback) activePlayback.child.kill();
        }
        request = cue;
      }
      next();
    } catch (error) {
      console.error(`Kokoro request failed: ${error.message}`);
    }
  }
  closed = true;
  while (playing || warming) await Promise.all([playing, warming]);
  player?.stdin.end();
}

main().catch((error) => {
  console.error(`Kokoro startup failed: ${error.message}`);
  process.exit(1);
});
