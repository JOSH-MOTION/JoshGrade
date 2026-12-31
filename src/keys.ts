export const mac = /Mac/.test(navigator.platform || navigator.userAgent);
/** A shortcut as this computer writes it: ⌘S or Ctrl+S. */
export const keys = (k: string, shift = false) => (mac ? `${shift ? "⇧" : ""}⌘${k}` : `Ctrl+${shift ? "Shift+" : ""}${k}`);
