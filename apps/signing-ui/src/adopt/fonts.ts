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
