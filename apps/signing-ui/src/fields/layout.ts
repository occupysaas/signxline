import type { Content, Field, Place } from "../api.ts";

interface Item {
  field: Field;
  place: Place;
}

export function sheets(content: Content) {
  const groups = new Map<string, Item[]>();
  const pages = content.documents.flatMap(doc => doc.pages.map((size, index) => {
    const page = index + 1;
    const items: Item[] = [];
    groups.set(`${doc.id}/${page}`, items);
    return { ...size, document: doc.id, name: doc.name, page, items };
  }));
  for (const field of content.fields) {
    for (const place of field.places) {
      groups.get(`${place.document}/${place.page}`)?.push({ field, place });
    }
  }
  return pages;
}

type Sheet = ReturnType<typeof sheets>[number];

export function layout(sheet: Sheet, width: number) {
  const scale = width / sheet.width;
  const height = sheet.height * scale;
  const targets = sheet.items.map(({ field, place }) => {
    const left = place.x * scale;
    const top = place.y * scale;
    const w = place.width * scale;
    const h = place.height * scale;
    let before = Math.min(left, Math.max(0, (24 - w) / 2));
    let after = Math.min(width - left - w, Math.max(0, (24 - w) / 2));
    let above = Math.min(top, Math.max(0, (24 - h) / 2));
    let below = Math.min(height - top - h, Math.max(0, (24 - h) / 2));

    // Split the gap on the axis with more space. Document order need
    // not put neighbouring marks next to one another.
    for (const { place: other } of sheet.items) {
      if (other === place) continue;
      const dx = other.x - place.x;
      const dy = other.y - place.y;
      const gapX = dx >= 0 ? dx - place.width : -dx - other.width;
      const gapY = dy >= 0 ? dy - place.height : -dy - other.height;
      if (Math.max(gapX, gapY) * scale >= 24) continue;
      if (gapX >= gapY && gapX >= 0) {
        if (dx > 0) after = Math.min(after, gapX * scale / 2);
        else before = Math.min(before, gapX * scale / 2);
      } else if (gapY >= 0) {
        if (dy > 0) below = Math.min(below, gapY * scale / 2);
        else above = Math.min(above, gapY * scale / 2);
      }
    }
    const style = {
      left: `${left}px`, top: `${top}px`, width: `${w}px`, height: `${h}px`,
      "--above": `${above}px`, "--below": `${below}px`,
      "--before": `${before}px`, "--after": `${after}px`,
      "--mark": `${Math.min(w, h)}px`,
      "--cx": `${w / 2}px`,
      "--cy": `${h / 2}px`,
      // A point of the PDF, as large as the page is shown.
      "--point": `${scale}px`,
      "--column": `${width}px`,
      "--room": `${width - left}px`,
    };
    return { field, place, style };
  });
  return { ...sheet, height, targets };
}

export function imageWidth(width: number, ratio: number) {
  const pixels = width * ratio;
  return pixels <= 480 ? 480 : pixels <= 960 ? 960 : 1600;
}

export function clipped(width: number, height: number, scrollWidth: number, scrollHeight: number) {
  return scrollWidth > width || scrollHeight > height;
}
