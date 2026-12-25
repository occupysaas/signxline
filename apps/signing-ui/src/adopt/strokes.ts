export type Point = { x: number; y: number; t: number };
export type Path = (ctx: CanvasRenderingContext2D, width: number) => void;

export function smooth(points: Point[]): Path {
  return (ctx, width) => {
    const first = points[0];
    if (!first) return;
    ctx.beginPath();
    ctx.lineWidth = width / 150;
    ctx.lineCap = "round";
    if (points.length === 1) {
      ctx.arc(first.x * width, first.y * width, ctx.lineWidth / 2, 0, Math.PI * 2);
      ctx.fill();
      return;
    }
    ctx.moveTo(first.x * width, first.y * width);
    for (let i = 1; i < points.length - 1; i++) {
      const a = points[i], b = points[i + 1];
      ctx.quadraticCurveTo(a.x * width, a.y * width,
        (a.x + b.x) * width / 2, (a.y + b.y) * width / 2);
    }
    const last = points[points.length - 1];
    ctx.lineTo(last.x * width, last.y * width);
    ctx.stroke();
  };
}

export function redraw(canvas: HTMLCanvasElement, strokes: Point[][], width: number, height: number) {
  if (canvas.width !== width) canvas.width = width;
  if (canvas.height !== height) canvas.height = height;
  const ctx = canvas.getContext("2d")!;
  ctx.clearRect(0, 0, width, height);
  for (const stroke of strokes) smooth(stroke)(ctx, width);
}
