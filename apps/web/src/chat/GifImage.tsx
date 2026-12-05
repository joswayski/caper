import { useContext, useEffect, useRef, type ImgHTMLAttributes } from "react";
import { useReducedMotion } from "../components/Picture.tsx";
import { MediaPreviewContext } from "./MediaPreviewContext.ts";

function drawStill(image: HTMLImageElement, still: HTMLCanvasElement) {
  if (!image.naturalWidth || !image.naturalHeight) return;
  const scale = Math.min(1, 720 / Math.max(image.naturalWidth, image.naturalHeight));
  still.width = Math.max(1, Math.round(image.naturalWidth * scale));
  still.height = Math.max(1, Math.round(image.naturalHeight * scale));
  still.getContext("2d")?.drawImage(image, 0, 0, still.width, still.height);
}

/** Keep the original GIF, not its still upload preview. The canvas gives
 * reduced-motion readers a still even when the upload has no preview. */
export default function GifImage({ alt, onLoad, ...props }: ImgHTMLAttributes<HTMLImageElement>) {
  const imageRef = useRef<HTMLImageElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const preview = useContext(MediaPreviewContext);
  const reduced = useReducedMotion();
  const needStill = preview || reduced;
  useEffect(() => {
    if (needStill && imageRef.current?.complete && canvas.current) {
      drawStill(imageRef.current, canvas.current);
    }
  }, [needStill, props.src]);
  return (
    <span className="chat-gif" role="img" aria-label={alt} data-still={preview || undefined}>
      <img
        ref={imageRef}
        {...props}
        alt=""
        onLoad={(event) => {
          if (needStill && canvas.current) drawStill(event.currentTarget, canvas.current);
          onLoad?.(event);
        }}
      />
      {needStill && <canvas ref={canvas} aria-hidden="true" />}
    </span>
  );
}
