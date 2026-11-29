# Colour versions of the upscaled picture: each of its colour families (cyan, blue, violet, magenta, gold) is turned to
# its own new hue, keeping black black, highlights white and roughly the same brightness.
import sys, numpy as np
from pathlib import Path
from PIL import Image

ANCHORS = [35, 195, 222, 268, 318]  # gold, cyan, blue, violet, magenta (degrees)
# name: (new hues in the same order, saturation)
VARIANTS = {
    "01-aurora": ([75, 172, 148, 190, 128], 1.0),
    "02-ember": ([48, 38, 18, 358, 335], 1.0),
    "03-gold": ([50, 46, 36, 28, 18], 0.88),
    "04-rose": ([28, 320, 338, 352, 8], 0.86),
    "05-ultraviolet": ([205, 248, 262, 285, 312], 1.0),
    "06-emerald": ([52, 168, 142, 118, 88], 0.95),
    "07-lagoon": ([158, 178, 192, 212, 236], 1.0),
    "08-crimson": ([34, 8, 354, 340, 322], 1.0),
    "09-sunset": ([46, 285, 305, 335, 14], 1.0),
    "10-glacier": ([188, 192, 205, 220, 232], 0.55),
    "11-candy": ([52, 178, 196, 292, 330], 0.95),
    "12-solar": ([8, 62, 52, 40, 18], 1.0),
    "13-pearl": ([36, 205, 218, 262, 320], 0.20),
    "14-graphite": ([35, 195, 222, 268, 318], 0.0),
}

def split(rgb):
    mx, mn = rgb.max(-1), rgb.min(-1)
    d = mx - mn
    safe = np.where(d > 0, d, 1)
    r, g, b = rgb[..., 0], rgb[..., 1], rgb[..., 2]
    h = np.where(mx == r, ((g - b) / safe) % 6, np.where(mx == g, (b - r) / safe + 2, (r - g) / safe + 4)) * 60
    return np.where(d > 0, h, 0), np.where(mx > 0, d / np.where(mx > 0, mx, 1), 0), mx

def join(h, s, v):
    out = np.empty(h.shape + (3,), np.float32)
    for k, n in enumerate((5, 3, 1)):
        t = (n + h / 60) % 6
        out[..., k] = v - v * s * np.clip(np.minimum(t, 4 - t), 0, 1)
    return out

def luma(rgb):
    lin = np.power(rgb, 2.2)
    return np.power(lin @ np.array([0.2126, 0.7152, 0.0722], np.float32), 1 / 2.2)

def turn(h, targets):
    out = np.zeros_like(h)
    for i, a in enumerate(ANCHORS):
        b = ANCHORS[(i + 1) % len(ANCHORS)]
        span = (b - a) % 360
        at = (h - a) % 360
        here = at < span
        delta = (targets[(i + 1) % len(ANCHORS)] - targets[i] + 180) % 360 - 180
        f = at[here] / span
        out[here] = (targets[i] + delta * f * f * (3 - 2 * f)) % 360
    return out

src_path, out_dir = Path(sys.argv[1]), Path(sys.argv[2])
rgb = np.asarray(Image.open(src_path).convert("RGB"), np.float32) / 255
h, s, v = split(rgb)
was = luma(rgb)
out_dir.mkdir(parents=True, exist_ok=True)
def save(a, name):
    Image.fromarray(np.clip(a * 255, 0, 255).round().astype(np.uint8)).save(out_dir / f"{name}.jpg", quality=91, subsampling=0, optimize=True)
save(rgb, "00-original")
for name, (targets, sat) in VARIANTS.items():
    new = join(turn(h, targets).astype(np.float32), np.clip(s * sat, 0, 1), v)
    now = luma(new)
    # part of the way back to the old brightness, so no colour turns glaring or muddy
    gain = np.power((was + 0.02) / (now + 0.02), 0.45)
    new = new * np.clip(gain, 0.6, 1.35)[..., None]
    save(new, name)
    print(name)
