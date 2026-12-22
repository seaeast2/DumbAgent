"""One local phrase in, 22.05 kHz mono PCM out. No shell or audio device."""
import ctypes as c
import sys

engine = c.CDLL("libespeak-ng.so.1")
# AUDIO_OUTPUT_SYNCHRONOUS returns samples to our callback, never to a speaker.
if engine.espeak_Initialize(2, 0, None, 0) != 22050 or engine.espeak_SetVoiceByName(b"ko"):
    sys.exit(1)


@c.CFUNCTYPE(c.c_int, c.POINTER(c.c_short), c.c_int, c.c_void_p)
def collect(samples, count, events):
    if samples and count > 0:
        sys.stdout.buffer.write(c.string_at(samples, count * 2))
    return 0


engine.espeak_SetSynthCallback(collect)
engine.espeak_Synth.argtypes = [
    c.c_char_p, c.c_size_t, c.c_uint, c.c_int, c.c_uint, c.c_uint, c.c_void_p, c.c_void_p,
]
text = sys.stdin.buffer.read(4096)
# UTF-8 plain text only. No SSML, phoneme commands or caller-provided options.
result = engine.espeak_Synth(text, len(text) + 1, 0, 1, 0, 1, None, None)
engine.espeak_Terminate()
sys.exit(result != 0)
