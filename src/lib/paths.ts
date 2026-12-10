export function baseName(folderPath: string): string {
  const cleaned = folderPath.replace(/[\\/]+$/, "");
  const parts = cleaned.split(/[\\/]/);
  return parts[parts.length - 1] || folderPath;
}

const IS_WINDOWS =
  typeof navigator !== "undefined" && /Windows/i.test(navigator.userAgent);

/**
 * Escapes a path for pasting into the shell, like native terminals do on file drop.
 * macOS/Linux: backslash-escapes metacharacters (`My Shot.png` -> `My\ Shot.png`),
 * leaving non-ASCII letters (e.g. "às" in pt-BR screenshot names) as-is.
 * Windows: `\` is the path separator, so paths with spaces or symbols are
 * double-quoted instead.
 */
export function shellEscapePath(path: string): string {
  if (IS_WINDOWS) {
    return /^[A-Za-z0-9_\-.,:\\/@+=%\u0080-\uffff]*$/.test(path)
      ? path
      : `"${path}"`;
  }
  return path.replace(/[^A-Za-z0-9_\-.,:/@+=%\u0080-\uffff]/g, "\\$&");
}
