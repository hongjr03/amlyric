export interface ParsedPlatformLink {
  platform: 'apple' | 'ncm' | 'qq';
  id: string;
  country?: string;
}

/**
 * Extracts platform & track ID from pasted Apple Music, Netease Cloud Music, or QQ Music URLs.
 */
export function parseMusicLink(input: string): ParsedPlatformLink | null {
  const trimmed = input.trim();
  if (!trimmed) return null;

  // Apple Music URL:
  // https://music.apple.com/cn/album/.../1707581519?i=1707581520
  // https://music.apple.com/us/song/the-blessing/1645308331
  const appleTrackQuery = trimmed.match(
    /music\.apple\.com\/([a-z]{2})\/(?:album|playlist)\/[^?#]+\?(?:[^#]*&)?i=(\d+)/i,
  );
  if (appleTrackQuery) {
    return {
      platform: 'apple',
      country: appleTrackQuery[1].toLowerCase(),
      id: appleTrackQuery[2],
    };
  }
  const appleSongPath = trimmed.match(/music\.apple\.com\/([a-z]{2})\/song\/[^?#]*\/(\d+)/i);
  if (appleSongPath) {
    return {
      platform: 'apple',
      country: appleSongPath[1].toLowerCase(),
      id: appleSongPath[2],
    };
  }

  // Netease Cloud Music URL:
  // https://music.163.com/#/song?id=1983292457
  // https://y.music.163.com/m/song?id=1983292457
  const ncmMatch = trimmed.match(/music\.163\.com\/.*[?&#]id=(\d+)/i);
  if (ncmMatch) {
    return {
      platform: 'ncm',
      id: ncmMatch[1],
    };
  }

  // QQ Music URL:
  // https://y.qq.com/n/ryqq/songDetail/001KEjQl07j8DG
  // https://y.qq.com/n/ryqq_v2/songDetail/001KEjQl07j8DG
  const qqMatch = trimmed.match(/y\.qq\.com\/.*\/songDetail\/([A-Za-z0-9]+)/i);
  if (qqMatch) {
    return {
      platform: 'qq',
      id: qqMatch[1],
    };
  }

  return null;
}
