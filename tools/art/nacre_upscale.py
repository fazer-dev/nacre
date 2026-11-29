# Upscale one picture to 5120x2880 without inventing wobbles: Real-ESRGAN averaged over the eight flips and turns,
# mixed with a sharpened Lanczos, then corrected so that shrinking the result gives the original back.
import sys, numpy as np
from PIL import Image, ImageFilter
from upscale import up4

W, H = 5120, 2880
src = Image.open(sys.argv[1]).convert("RGB")
ops = [None, Image.FLIP_LEFT_RIGHT, Image.FLIP_TOP_BOTTOM, Image.ROTATE_180, Image.TRANSPOSE, Image.TRANSVERSE, Image.ROTATE_90, Image.ROTATE_270]
undo = {Image.ROTATE_90: Image.ROTATE_270, Image.ROTATE_270: Image.ROTATE_90}
total = None
for op in ops:
    big = up4(src if op is None else src.transpose(op))
    if op is not None:
        big = big.transpose(undo.get(op, op))
    a = np.asarray(big, np.float32)
    total = a if total is None else total + a
ai = Image.fromarray(np.clip(total / 8, 0, 255).round().astype(np.uint8)).resize((W, H), Image.LANCZOS)
plain = src.resize((W, H), Image.LANCZOS).filter(ImageFilter.UnsharpMask(radius=2.2, percent=70, threshold=1))
out = 0.68 * np.asarray(ai, np.float32) + 0.32 * np.asarray(plain, np.float32)
want = np.asarray(src, np.float32)
for _ in range(2):
    small = np.asarray(Image.fromarray(np.clip(out, 0, 255).round().astype(np.uint8)).resize(src.size, Image.BOX), np.float32)
    diff = want - small
    up = np.stack([np.asarray(Image.fromarray(diff[..., k], "F").resize((W, H), Image.BICUBIC)) for k in range(3)], -1)
    out = out + 0.6 * up
# true black stays black; a whisper of grain elsewhere against banding
luma = out @ np.array([0.2126, 0.7152, 0.0722], np.float32)
grain = np.random.default_rng(7).normal(0, 0.8, luma.shape).astype(np.float32) * np.clip((luma - 3) / 20, 0, 1)
out = out + grain[..., None]
out[luma < 2.0] = 0
Image.fromarray(np.clip(out, 0, 255).round().astype(np.uint8)).save(sys.argv[2])
