/// <reference types="vite/client" />

// Only offer the common Latin subset of the three script faces.
export function choices(text: string, loaded: string[]) {
  const script = /^[a-zA-Z ]+$/.test(text) ? loaded : [];
  return [...script, "sans-serif", "serif"];
}

const files = import.meta.glob<string>("./fonts/*.woff2", { query: "?url", import: "default" });
export async function scripts() {
  const loaded: string[] = [];
  for (const name of ["Pacifico", "Sacramento", "Yellowtail"]) {
    const file = files[`./fonts/${name}.woff2`];
    if (!file) continue;
    try {
      const face = await new FontFace(name, `url("${await file()}")`).load();
      document.fonts.add(face);
      loaded.push(name);
    } catch {
      // A failed download leaves the native choices available.
    }
  }
  return loaded;
}

// Fallback fonts can use different boxes or leave noncharacters blank.
export function missingGlyph(text: string, face: string) {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 80;
  const ctx = canvas.getContext("2d")!;
  ctx.font = "48px " + face;
  function pixels(character: string) {
    ctx.clearRect(0, 0, 80, 80);
    ctx.fillText(character, 8, 56);
    return ctx.getImageData(0, 0, 80, 80).data;
  }
  const boxes = ["\u0378", "\uffff", "\u{10fffd}"].map(pixels).filter(data => data.some(Boolean));
  let visible = false;
  for (const character of new Set(text)) {
    if (/\s/u.test(character)) continue;
    const data = pixels(character);
    if (!data.some(Boolean)) {
      if (/[\p{M}\p{Cf}\p{Default_Ignorable_Code_Point}]/u.test(character)) continue;
      return true;
    }
    if (/\p{Cn}/u.test(character) || boxes.some(box => data.every((v, i) => v === box[i]))) return true;
    visible = true;
  }
  return !visible;
}
