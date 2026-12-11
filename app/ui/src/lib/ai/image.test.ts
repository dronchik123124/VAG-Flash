import { describe, expect, it } from 'vitest';
import { FULL, cropFromPoints, plan, splitDataUrl, usableCrop } from './image.ts';

describe('image helpers', () => {
  it('downscales the long edge to 1568 and never upscales', () => {
    expect(plan(4032, 3024, FULL)).toMatchObject({ width: 1568, height: 1176 });
    expect(plan(3024, 4032, FULL)).toMatchObject({ width: 1176, height: 1568 });
    expect(plan(800, 600, FULL)).toMatchObject({ width: 800, height: 600 });
  });

  it('crops before scaling', () => {
    const p = plan(4000, 3000, { x: 0.25, y: 0.5, width: 0.5, height: 0.25 });
    expect(p).toEqual({ sx: 1000, sy: 1500, sw: 2000, sh: 750, width: 1568, height: 588 });
  });

  it('builds crops from any drag direction and keeps them inside', () => {
    const crop = cropFromPoints(0.8, 0.9, 0.2, -0.5);
    expect(crop.x).toBeCloseTo(0.2);
    expect(crop.y).toBe(0);
    expect(crop.width).toBeCloseTo(0.6);
    expect(crop.height).toBeCloseTo(0.9);
    expect(usableCrop(cropFromPoints(0.5, 0.5, 0.51, 0.9))).toEqual(FULL);
  });

  it('splits data URLs', () => {
    expect(splitDataUrl('data:image/jpeg;base64,QUJD')).toEqual({
      mediaType: 'image/jpeg',
      data: 'QUJD'
    });
    expect(splitDataUrl('blob:abc')).toBeNull();
  });
});
