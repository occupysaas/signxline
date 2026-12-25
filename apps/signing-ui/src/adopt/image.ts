export function clearBackground(image: ImageData): ImageData {
  const { data } = image;
  for (let i = 0; i < data.length; i += 4) {
    const light = Math.min(data[i], data[i + 1], data[i + 2]);
    if (light > 200) data[i + 3] *= Math.max(0, (245 - light) / 45);
  }
  return image;
}

function fit(width: number, height: number, scale = Math.min(1, 1600 / width, 600 / height)) {
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.floor(width * scale));
  canvas.height = Math.max(1, Math.floor(height * scale));
  return canvas;
}

export async function toPng(source: HTMLCanvasElement | ImageBitmap, background = false): Promise<Blob> {
  const canvas = fit(source.width, source.height);
  const { width, height } = canvas;
  const ctx = canvas.getContext("2d")!;
  ctx.drawImage(source, 0, 0, width, height);
  const image = ctx.getImageData(0, 0, width, height);
  if (background) clearBackground(image);
  let left = width, right = -1, top = height, bottom = -1;
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      if (!image.data[(y * width + x) * 4 + 3]) continue;
      left = Math.min(left, x);
      right = Math.max(right, x);
      top = Math.min(top, y);
      bottom = y;
    }
  }
  if (right < 0) throw new Error("empty");
  let out = fit(right - left + 1, bottom - top + 1);
  out.getContext("2d")!.putImageData(image, -left, -top);
  for (;;) {
    const png = await new Promise<Blob | null>(resolve => out.toBlob(resolve, "image/png"));
    if (!png) throw new Error("encode");
    if (png.size <= 1048576) return png;
    if (out.width === 1 && out.height === 1) throw new Error("size");
    const smaller = fit(out.width, out.height, 0.75);
    smaller.getContext("2d")!.drawImage(out, 0, 0, smaller.width, smaller.height);
    out = smaller;
  }
}

// Read IHDR or the JPEG start of frame before asking the browser to decode.
function dimensions(v: DataView) {
  const u = (i: number) => v.getUint8(i);
  if (v.getUint32(0) === 0x89504e47 && v.getUint32(4) === 0x0d0a1a0a &&
      v.getUint32(8) === 13 && v.getUint32(12) === 0x49484452) {
    return [v.getUint32(16), v.getUint32(20)];
  }
  if (v.getUint16(0) === 0xffd8) {
    let i = 2;
    while (u(i++) === 255) {
      while (u(i) === 255) i++;
      const marker = u(i++);
      const length = v.getUint16(i);
      if (length < 2 || marker === 0xda || marker === 0xd9) break;
      if (marker >= 0xc0 && marker <= 0xcf && ![0xc4, 0xc8, 0xcc].includes(marker)) {
        return [v.getUint16(i + 5), v.getUint16(i + 3)];
      }
      i += length;
    }
  }
  throw new Error("format");
}

export async function photo(file: File) {
  if (file.size > 20000000) throw new Error("size");
  const [w,h] = dimensions(new DataView(await file.arrayBuffer()));
  if (!w || !h || w * h > 50000000) throw new Error("dimensions");
  const image = await createImageBitmap(file);
  try {
    return await toPng(image, true);
  } finally {
    image.close();
  }
}
