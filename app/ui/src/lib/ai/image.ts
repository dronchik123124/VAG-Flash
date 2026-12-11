/** Longest edge the API reads an image at without downscaling it again. */
export const MAX_EDGE = 1568;

/** Crop in fractions of the image, 0 to 1, origin top left. */
export interface Crop {
  x: number;
  y: number;
  width: number;
  height: number;
}

export const FULL: Crop = { x: 0, y: 0, width: 1, height: 1 };

const clamp = (v: number) => Math.min(1, Math.max(0, v));

/** The rectangle spanned by two pointer positions, inside the image. */
export function cropFromPoints(ax: number, ay: number, bx: number, by: number): Crop {
  const x1 = clamp(Math.min(ax, bx));
  const y1 = clamp(Math.min(ay, by));
  const x2 = clamp(Math.max(ax, bx));
  const y2 = clamp(Math.max(ay, by));
  return { x: x1, y: y1, width: x2 - x1, height: y2 - y1 };
}

/** A drag shorter than this is a click, which keeps the whole image. */
export function usableCrop(crop: Crop): Crop {
  return crop.width < 0.05 || crop.height < 0.05 ? FULL : crop;
}

/** Pixel source rectangle and output size, never upscaled. */
export function plan(
  imageWidth: number,
  imageHeight: number,
  crop: Crop,
  maxEdge: number = MAX_EDGE
): { sx: number; sy: number; sw: number; sh: number; width: number; height: number } {
  const sx = Math.round(crop.x * imageWidth);
  const sy = Math.round(crop.y * imageHeight);
  const sw = Math.max(1, Math.round(crop.width * imageWidth));
  const sh = Math.max(1, Math.round(crop.height * imageHeight));
  const scale = Math.min(1, maxEdge / Math.max(sw, sh));
  return {
    sx,
    sy,
    sw,
    sh,
    width: Math.max(1, Math.round(sw * scale)),
    height: Math.max(1, Math.round(sh * scale))
  };
}

/** `data:image/jpeg;base64,AAAA` to its parts. */
export function splitDataUrl(url: string): { mediaType: string; data: string } | null {
  const match = /^data:([a-z]+\/[a-z0-9.+-]+);base64,(.+)$/i.exec(url);
  if (!match) return null;
  return { mediaType: match[1] ?? '', data: match[2] ?? '' };
}

/** What the photo reader hands to the car form. */
export interface PhotoValues {
  train?: string;
  muVersion?: string;
  hardwarePartNumber?: string;
}
