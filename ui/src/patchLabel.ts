/** 옛 패치 번호(16.23)를 연도식(26.23)으로 표시. 값은 그대로 두고 화면 글자만 바꾼다. */
export function patchLabel(version: string): string {
  const match = /^(\d+)\.(\d+)/.exec(version.trim());
  if (!match) return version;
  const major = Number(match[1]);
  const minor = (match[2] ?? '').padStart(2, '0');
  return `${major < 20 ? major + 10 : major}.${minor}`;
}
