# Speaks lines with Qwen3-TTS VoiceDesign (Apache-2.0). Reads one job as JSON from stdin, writes one JSON line per file.
#   {"model": dir, "device": "auto", "voices": {key: {"like": words, "seed": 1, "pitch": [215, 330] or null, "code": file.json, "wav": file.wav, "text": sentence, "language": "English"}},
#    "lines": [{"voice": key, "text": ..., "language": "English", "how": words, "loud": 0.1, "speed": 1, "path": file.wav}]}
# One person keeps one voice: a first sentence is spoken after the description and kept as codes; every later line is
# spoken as if it followed that sentence, and only the feeling in the instruction changes.
import importlib.abc, importlib.machinery, json, os, sys, time, types, wave


class Unused(importlib.abc.MetaPathFinder, importlib.abc.Loader):
    """The package also reads sound files and has a web page. None of that is used here, so it is not installed."""
    names = {"sox", "soxr", "soundfile", "librosa", "onnxruntime", "torchaudio", "gradio"}

    def find_spec(self, name, path=None, target=None):
        return importlib.machinery.ModuleSpec(name, self, is_package=True) if name.split(".")[0] in self.names else None

    def create_module(self, spec):
        class Empty(types.ModuleType):
            def __getattr__(self, key):
                if key.startswith("__"):
                    raise AttributeError(key)
                return None
        return Empty(spec.name)

    def exec_module(self, module):
        pass


sys.meta_path.insert(0, Unused())
os.environ.update(HF_HUB_OFFLINE="1", TRANSFORMERS_OFFLINE="1", HF_HUB_DISABLE_TELEMETRY="1", TOKENIZERS_PARALLELISM="false")
out, sys.stdout = sys.stdout, sys.stderr


def tell(**v):
    out.write(json.dumps(v) + "\n")
    out.flush()


import numpy as np
import torch
from qwen_tts import Qwen3TTSModel

job = json.load(sys.stdin)
device = job.get("device", "auto")
if device == "auto":
    device = "cuda:0" if torch.cuda.is_available() and torch.cuda.mem_get_info()[0] > 4.8e9 else "cpu"
torch.set_num_threads(max(1, min(8, (os.cpu_count() or 4) // 2)))
start = time.time()
model = Qwen3TTSModel.from_pretrained(job["model"], device_map=device, dtype=torch.bfloat16, attn_implementation="sdpa")
model.model.generate_speaker_prompt = lambda p: [None] * len(p["ref_code"])  # no recording of anybody: only what it said itself
tell(ready=True, device=device, seconds=round(time.time() - start, 1))
RATE = 24000
DENSE = ("Chinese", "Japanese", "Korean")  # one sign is a syllable or a word


def generate(items, seed):
    """Several lines at once, which takes hardly longer than one. An item: text, instruction, language, (codes, words) said before or None."""
    torch.manual_seed(seed)
    ids = model._tokenize_texts([model._build_assistant_text(t) for t, *_ in items])
    told = model._tokenize_texts([model._build_instruct_text(i) for _, i, *_ in items])
    # 12.5 codes a second; more than twice what the text needs means that it does not find the end
    more = model._merge_generate_kwargs(max_new_tokens=max(30 + int(len(t) * (7 if l in DENSE else 2.4)) for t, _, l, _ in items))
    before = [b for *_, b in items]
    if before[0] is not None:
        n = len(items)
        more.update(ref_ids=model._tokenize_texts([model._build_ref_text(b[1]) for b in before]), voice_clone_prompt=dict(ref_code=[b[0] for b in before], icl_mode=[True] * n, x_vector_only_mode=[False] * n, ref_spk_embedding=[None] * n))
    all_codes, _ = model.model.generate(input_ids=ids, instruct_ids=told, languages=[l for _, _, l, _ in items], non_streaming_mode=True, **more)
    out = []
    for codes, b in zip(all_codes, before):
        whole = codes if b is None else torch.cat([b[0].to(codes.device), codes])
        sound = np.asarray(model.model.speech_tokenizer.decode([{"audio_codes": whole}])[0][0], dtype=np.float32)
        out.append((sound[int((len(whole) - len(codes)) / len(whole) * len(sound)):], codes))
    return out


def level(x, n=480):
    k = len(x) // n
    return np.sqrt(np.mean(x[: k * n].reshape(k, n) ** 2, axis=1) + 1e-12) if k else np.zeros(1)


def tidy(x, loud):
    """Without silence before and behind, at a steady loudness."""
    e = level(x)
    on = np.nonzero(e > max(0.004, 0.06 * e.max()))[0]
    if len(on) == 0:
        return x
    x = x[max(0, on[0] * 480 - 1200): (on[-1] + 1) * 480 + 2400].copy()
    e = level(x)
    x *= loud / max(1e-4, float(np.sqrt(np.mean(e[e > 0.25 * e.max()] ** 2))))
    n = min(len(x) // 4, 240)
    x[:n] *= np.linspace(0, 1, n)
    x[-n:] *= np.linspace(1, 0, n)
    return x


def soft(x):
    """Peaks are rounded instead of cut."""
    a = np.abs(x)
    return np.where(a > 0.6, np.sign(x) * (0.6 + 0.35 * np.tanh((a - 0.6) / 0.35)), x)


def pace(x, speed):
    """Faster or slower at the same pitch: overlapping pieces, each moved to where it fits best."""
    if abs(speed - 1) < 0.03:
        return x
    n, look = 960, 240
    hop, win = n // 2, np.hanning(n).astype(np.float32)
    x = np.pad(x, (look, n + look))
    y = np.zeros(int(len(x) / speed) + 2 * n, dtype=np.float32)
    at, last = 0, None
    while True:
        i = int(at * speed)
        if i + n + 2 * look + hop > len(x):
            break
        j = i + look
        if last is not None:
            want = x[last + hop: last + hop + n]
            part = x[i: i + n + 2 * look]
            j = i + int(np.argmax(np.correlate(part, want, "valid")))
        y[at: at + n] += x[j: j + n] * win
        last, at = j, at + hop
    return y[: at + hop]


def write(path, x):
    os.makedirs(os.path.dirname(path) or ".", exist_ok=True)
    with wave.open(path + ".part", "wb") as f:
        f.setparams((1, 2, RATE, 0, "NONE", ""))
        f.writeframes((np.clip(x, -1, 1) * 32767).astype("<i2").tobytes())
    os.replace(path + ".part", path)


def fits(text, language, x):
    """How far the length is from what the text needs; 0 is fine."""
    want = len(text) / (5.0 if language in DENSE else 14.0) + 0.4
    r = len(x) / RATE / want
    return max(0.0, 0.45 - r) * 3 + max(0.0, r - (2.6 if len(text) > 20 else 4.0))


def pitch(x):
    """The middle height of a voice in Hz."""
    x = (x[: len(x) // 2 * 2].reshape(-1, 2)).mean(axis=1)
    rate, n, low, high = RATE // 2, 1024, 65, 600
    found = []
    for i in range(0, len(x) - n, n // 2):
        w = x[i: i + n] * np.hanning(n)
        if np.sqrt(np.mean(x[i: i + n] ** 2)) < 0.3 * np.sqrt(np.mean(x ** 2)):
            continue
        f = np.fft.rfft(w, 2 * n)
        r = np.fft.irfft(f * np.conj(f))[:n] / (np.arange(n, 0, -1) / n + 0.2)
        a, b = rate // high, rate // low
        top = r[a:b].max()
        if top < 0.45 * r[0]:
            continue
        # the shortest lag that is nearly as good as the best: the others are its multiples
        for j in range(a, b):
            if r[j] > 0.86 * top and r[j] >= r[j - 1] and r[j] >= r[j + 1]:
                found.append(rate / j)
                break
    return float(np.median(found)) if found else 0.0


def speak(items, seeds, done, height, at_once=6):
    """Every item until its length and its pitch fit. Now and then the model goes on talking, stops too early or squeaks: then
    once more with another seed and a word about the pitch. `height(i)`: lowest and highest pitch, or None."""
    best, more, left = {}, [""] * len(items), sorted(range(len(items)), key=lambda i: len(items[i][0]))
    for turn in range(3):
        again = []
        while left:
            now = [i for i in left if seeds[i] == seeds[left[0]]][:at_once]
            left = [i for i in left if i not in now]
            told = [(items[i][0], items[i][1] + more[i], *items[i][2:]) for i in now]
            for i, (sound, code) in zip(now, generate(told, seeds[now[0]] + 100 * turn)):
                sound = tidy(sound, 0.1)
                off, range_, p = fits(items[i][0], items[i][2], sound), height(i), pitch(sound)
                said = more[i]
                if range_ and p:
                    off += max(0.0, range_[0] / p - 1, p / range_[1] - 1)
                    more[i] = LOWER if p > range_[1] else HIGHER if p < range_[0] else more[i]
                if i not in best or off < best[i][0]:
                    best[i] = (off, sound, code, said)
                if off > 0 and turn < 2:
                    again.append(i)
                else:
                    done(i, *best[i])
        left = again


LOWER, HIGHER = " A natural voice in a low, relaxed pitch, not high, not childish.", " A light voice in a higher pitch."
voices, new = {}, []
for key, v in job["voices"].items():
    if os.path.exists(v["code"]):
        with open(v["code"]) as f:
            old = json.load(f)
        voices[key] = (torch.tensor(old["codes"], dtype=torch.long), v["text"])
        v.update(more=old.get("more", ""), heard=old.get("pitch", 0))
    else:
        new.append((key, v))


def keep_voice(i, off, sound, code, more):
    key, v = new[i]
    v.update(more=more, heard=pitch(sound))
    write(v["wav"], soft(sound))
    with open(v["code"] + ".part", "w") as f:
        json.dump({"like": v["like"], "more": more, "seed": v["seed"], "pitch": v["heard"], "text": v["text"], "codes": code.tolist()}, f)
    os.replace(v["code"] + ".part", v["code"])
    voices[key] = (code, v["text"])
    tell(voice=key, path=v["wav"], seconds=round(len(sound) / RATE, 2), pitch=round(v["heard"]), doubtful=off > 0)


def keep_line(i, off, sound, code, more):
    line = job["lines"][i]
    p = pitch(sound)
    sound = soft(pace(sound * line.get("loud", 0.1) / 0.1, line.get("speed", 1.0)))
    write(line["path"], sound)
    tell(line=i, path=line["path"], seconds=round(len(sound) / RATE, 2), pitch=round(p), doubtful=off > 0)


speak([(v["text"], v["like"] + " Speaks calmly and clearly.", v["language"], None) for _, v in new], [v["seed"] for _, v in new], keep_voice, lambda i: new[i][1].get("pitch"))
lines, of = job["lines"], lambda line: job["voices"][line["voice"]]
# a feeling moves the voice up or down, but it stays the same person
around = lambda v: (v["heard"] * 0.7, v["heard"] * 1.35) if v["heard"] else None
speak([(l["text"], f'{of(l)["like"]}{of(l)["more"]} {l["how"]}'.strip(), l["language"], voices[l["voice"]]) for l in lines], [of(l)["seed"] + 1000 * (l.get("take", 1) - 1) for l in lines], keep_line, lambda i: around(of(lines[i])))
