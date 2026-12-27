import { describe, expect, it } from 'vitest';
import { formatBytes, formatDateTime, formatPageSize } from './bytes.ts';

describe('formatBytes', () => {
  it('uses decimal units with one decimal', () => {
    expect(formatBytes(31_037_849_600, 'en')).toBe('31 GB');
    expect(formatBytes(7_947_157_504, 'en')).toBe('7.9 GB');
    expect(formatBytes(512, 'en')).toBe('512 byte');
    expect(formatBytes(1_500_000_000_000, 'en')).toBe('1.5 TB');
  });

  it('follows the locale', () => {
    expect(formatBytes(7_947_157_504, 'uk')).toContain('7,9');
  });
});

describe('formatDateTime', () => {
  it('keeps text it cannot parse', () => {
    expect(formatDateTime('20261205T000000Z', 'en')).toBe('20261205T000000Z');
    expect(formatDateTime('2026-12-05T01:02:03Z', 'en')).toMatch(/2026/);
  });
});

describe('formatPageSize', () => {
  it('translates a size taken from a page and keeps what it cannot read', () => {
    expect(formatPageSize('1.4 GB', 'en')).toBe('1.4 GB');
    expect(formatPageSize('1.4 GB', 'uk')).toMatch(/1,4\sГБ/);
    expect(formatPageSize('about a gigabyte', 'uk')).toBe('about a gigabyte');
  });
});
