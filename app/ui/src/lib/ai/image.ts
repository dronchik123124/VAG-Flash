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

/** A photo ready to be sent: JPEG, long edge at most 1568 px. */
export interface EncodedPhoto {
  url: string;
  mediaType: string;
  data: string;
}

/** Photos one message can carry; the Rust side refuses more. */
export const MAX_PHOTOS = 10;

function read(file: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === 'string') resolve(reader.result);
      else reject(new Error('unreadable image'));
    };
    reader.onerror = () => {
      reject(new Error('unreadable image'));
    };
    reader.readAsDataURL(file);
  });
}

/** Goes through a data URL because the page's CSP does not allow blob images. */
export async function encodePhoto(file: Blob): Promise<EncodedPhoto | null> {
  const image = new Image();
  image.src = await read(file);
  await image.decode();
  const size = plan(image.naturalWidth, image.naturalHeight, FULL);
  const canvas = document.createElement('canvas');
  canvas.width = size.width;
  canvas.height = size.height;
  const context = canvas.getContext('2d');
  if (!context) return null;
  context.drawImage(image, 0, 0, size.width, size.height);
  const url = canvas.toDataURL('image/jpeg', 0.9);
  const parts = splitDataUrl(url);
  return parts && { url, ...parts };
}
