import { open as openNativeDialog } from "@tauri-apps/plugin-dialog";

/**
 * Opens a native OS folder picker dialog via `tauri-plugin-dialog`.
 * Returns the selected folder path, or `null` if canceled.
 */
export async function pickFolderDialog(
  title: string,
  defaultPath?: string
): Promise<string | null> {
  const trimmed = defaultPath?.trim();
  const options: {
    directory: true;
    multiple: false;
    title: string;
    defaultPath?: string;
  } = {
    directory: true,
    multiple: false,
    title,
  };
  // Only pass defaultPath when it looks like a concrete absolute path (not `~`).
  if (trimmed && !trimmed.startsWith("~")) {
    options.defaultPath = trimmed;
  }
  const selected = await openNativeDialog(options);
  if (typeof selected === "string" && selected.trim().length > 0) {
    return selected;
  }
  return null;
}

/**
 * Opens a native OS file picker dialog filtered to source extensions (e.g. `["py"]` or `["cpp", "cc", "cxx"]`).
 */
export async function pickSourceFileDialog(
  title: string,
  extensions: string[],
  defaultPath?: string
): Promise<string | null> {
  const trimmed = defaultPath?.trim();
  const options: {
    directory: false;
    multiple: false;
    title: string;
    filters: Array<{ name: string; extensions: string[] }>;
    defaultPath?: string;
  } = {
    directory: false,
    multiple: false,
    title,
    filters: [{ name: "ROS 2 Node Source", extensions }],
  };
  if (trimmed && !trimmed.startsWith("~")) {
    options.defaultPath = trimmed;
  }
  const selected = await openNativeDialog(options);
  if (typeof selected === "string" && selected.trim().length > 0) {
    return selected;
  }
  return null;
}
