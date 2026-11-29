import sys, time, torch, numpy as np
from PIL import Image
from spandrel import ModelLoader, ImageModelDescriptor

dev = torch.device("cuda")
model = ModelLoader().load_from_file("models/RealESRGAN_x4plus.pth")
assert isinstance(model, ImageModelDescriptor)
model.to(dev).eval().half()

@torch.no_grad()
def up4(img: Image.Image, tile=400, pad=24):
    a = torch.from_numpy(np.asarray(img.convert("RGB"))).permute(2, 0, 1).float().div(255)[None].to(dev).half()
    _, _, H, W = a.shape
    out = torch.zeros(1, 3, H * 4, W * 4, device=dev, dtype=torch.half)
    for y in range(0, H, tile):
        for x in range(0, W, tile):
            y0, x0 = max(0, y - pad), max(0, x - pad)
            y1, x1 = min(H, y + tile + pad), min(W, x + tile + pad)
            r = model(a[:, :, y0:y1, x0:x1])
            ys, xs = (y - y0) * 4, (x - x0) * 4
            h, w = min(tile, H - y) * 4, min(tile, W - x) * 4
            out[:, :, y * 4:y * 4 + h, x * 4:x * 4 + w] = r[:, :, ys:ys + h, xs:xs + w]
    arr = (out[0].clamp(0, 1).permute(1, 2, 0).float().cpu().numpy() * 255).round().astype(np.uint8)
    return Image.fromarray(arr)

if __name__ == "__main__":
    src, dst = sys.argv[1], sys.argv[2]
    w, h = (int(sys.argv[3]), int(sys.argv[4])) if len(sys.argv) > 4 else (3840, 2160)
    t = time.time()
    im = Image.open(src)
    big = up4(im)
    # cover-fit to the target size, then Lanczos down from the 4x result (sharper than upscaling directly)
    s = max(w / big.width, h / big.height)
    nw, nh = round(big.width * s), round(big.height * s)
    big = big.resize((nw, nh), Image.LANCZOS)
    l, tp = (nw - w) // 2, (nh - h) // 2
    out = big.crop((l, tp, l + w, tp + h))
    # a whisper of dither so smooth gradients do not band after JPEG
    arr = np.asarray(out).astype(np.float32)
    arr += np.random.default_rng(7).normal(0, 1.0, arr.shape[:2])[..., None]
    Image.fromarray(np.clip(arr, 0, 255).round().astype(np.uint8)).save(dst, quality=92, subsampling=0, optimize=True)
    print(f"{src} -> {dst} {w}x{h} in {time.time()-t:.1f}s")
