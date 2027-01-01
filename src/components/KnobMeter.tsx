import { useEffect, useRef } from "react";
import { matrixStore } from "../families/dice-eap/matrixStore";

const SEGMENTS = 36;
const START = (135 * Math.PI) / 180;
const SWEEP = (270 * Math.PI) / 180;
const STOPS = [0, 0.72, 0.9, 1];
const COLORS = [[0x5a, 0xb8, 0x86], [0x7f, 0xc4, 0x69], [0xd7, 0xbc, 0x57], [0xe1, 0x73, 0x5f]];

function colorAt(position: number): string {
  const index = Math.max(0, STOPS.findIndex((stop) => position <= stop) - 1);
  const fraction = (position - STOPS[index]) / (STOPS[index + 1] - STOPS[index]);
  const rgb = COLORS[index].map((from, channel) => Math.round(from + (COLORS[index + 1][channel] - from) * fraction));
  return `rgb(${rgb.join()})`;
}

/**
 * Post-fader level ring drawn over a matrix knob. It is a canvas rather than SVG because WebKitGTK
 * without DMABUF repaints nearly the whole view when several SVGs change in one frame.
 */
export function KnobMeter({ col, db }: { col: number; db: number }) {
  const ref = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const canvas = ref.current;
    const context = canvas?.getContext("2d");
    if (!canvas || !context) return;
    let drawn = "";

    function draw() {
      if (!canvas || !context) return;
      const peak = matrixStore.getInputPeak(col);
      const progress = peak === null ? 0 : Math.max(0, Math.min(1, (peak + db + 60) / 66));
      const size = Math.round(canvas.clientWidth * window.devicePixelRatio);
      const key = `${size}:${Math.round(progress * 270)}`;
      if (!size || key === drawn) return;
      drawn = key;
      if (canvas.width !== size) canvas.width = canvas.height = size;
      // Same 48x48 coordinate space as the knob's SVG viewBox.
      context.setTransform(size / 48, 0, 0, size / 48, 0, 0);
      context.clearRect(0, 0, 48, 48);
      context.lineWidth = 2.5;
      for (let index = 0; index < SEGMENTS && index / SEGMENTS < progress; index++) {
        const start = index / SEGMENTS;
        const end = Math.min((index + 1) / SEGMENTS, progress);
        context.strokeStyle = colorAt((start + end) / 2);
        context.beginPath();
        context.arc(24, 24, 21, START + SWEEP * start, START + SWEEP * end);
        context.stroke();
      }
    }

    const observer = new ResizeObserver(draw);
    observer.observe(canvas);
    const unsubscribe = matrixStore.subscribeInputPeak(col, draw);
    draw();
    return () => {
      observer.disconnect();
      unsubscribe();
    };
  }, [col, db]);

  return <canvas ref={ref} className="rotary-meter" aria-hidden="true" />;
}
