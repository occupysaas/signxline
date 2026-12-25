// Estimate the darker end of the paper, including shadow. Ignore dark and
// saturated ink when sampling. Feather the edge below the paper threshold.
export function clearBackground(image: ImageData): ImageData {
  const { data } = image;
  const histogram = new Uint32Array(256);
  let transparent = 0;
  let samples = 0;
  for (let i = 0; i < data.length; i += 4) {
    const light = Math.min(data[i], data[i + 1], data[i + 2]);
    if (!data[i + 3]) transparent++;
    else if (light >= 150) {
      histogram[light]++;
      samples++;
    }
  }
  if (!samples || transparent > data.length / 8) return image;
  let paper = 150;
  let remaining = samples * 0.02;
  while (paper < 255 && remaining > histogram[paper]) remaining -= histogram[paper++];
  for (let i = 0; i < data.length; i += 4) {
    const light = Math.min(data[i], data[i + 1], data[i + 2]);
    data[i + 3] *= Math.min(1, Math.max(0, (paper - 18 - light) / 45));
  }
  return image;
}

export function scale(width: number, height: number, ratio = Math.min(1, 1600 / width, 600 / height)) {
  return [Math.max(1, Math.floor(width * ratio)), Math.max(1, Math.floor(height * ratio))];
}

function canvas(width: number, height: number) {
  const element = document.createElement("canvas");
  element.width = width;
  element.height = height;
  return element;
}

export function crop(image: ImageData) {
  const { width, height } = image;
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
  return { left, top, width: right - left + 1, height: bottom - top + 1 };
}

export async function toPng(source: HTMLCanvasElement | ImageBitmap, background = false): Promise<Blob> {
  const original = canvas(source.width, source.height);
  const ctx = original.getContext("2d")!;
  ctx.drawImage(source, 0, 0);
  const image = ctx.getImageData(0, 0, original.width, original.height);
  if (background) {
    clearBackground(image);
    // Ink must stand out from a white page. Specks can survive when the strokes
    // have faded, so a share of all that is left must, not just some of it.
    const { data } = image;
    let strong = 0;
    let visible = 0;
    for (let i = 0; i < data.length; i += 4) {
      if (data[i + 3] > 20) visible++;
      if (data[i + 3] > 100 && Math.min(data[i], data[i + 1], data[i + 2]) < 200) strong++;
    }
    if (strong < 4 || strong * 10 < visible) throw new Error("faint");
  }
  const { left, top, width, height } = crop(image);
  if (background) ctx.putImageData(image, 0, 0, left, top, width, height);
  const [w, h] = scale(width, height);
  let out = canvas(w, h);
  out.getContext("2d")!.drawImage(original, left, top, width, height, 0, 0, w, h);
  original.width = 0;
  for (;;) {
    const png = await new Promise<Blob | null>(resolve => out.toBlob(resolve, "image/png"));
    if (!png) throw new Error("encode");
    if (png.size <= 1048576) return png;
    if (out.width === 1 && out.height === 1) throw new Error("size");
    const [nextWidth, nextHeight] = scale(out.width, out.height, 0.75);
    const smaller = canvas(nextWidth, nextHeight);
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
