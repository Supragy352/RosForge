import { beforeEach, describe, expect, it, vi } from "vitest";
import { pickFolderDialog } from "./dialog";

const openMock = vi.hoisted(() => vi.fn());

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: openMock,
}));

describe("pickFolderDialog", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("opens a single-folder dialog and returns selected path", async () => {
    openMock.mockResolvedValue("/home/dev/my_ros2_ws");
    const result = await pickFolderDialog("Pick Workspace", "/home/dev");
    expect(result).toBe("/home/dev/my_ros2_ws");
    expect(openMock).toHaveBeenCalledWith({
      directory: true,
      multiple: false,
      title: "Pick Workspace",
      defaultPath: "/home/dev",
    });
  });

  it("omits defaultPath when given a tilde path and returns null on cancel", async () => {
    openMock.mockResolvedValue(null);
    const result = await pickFolderDialog("Pick Workspace", "~/rosforge_ws");
    expect(result).toBeNull();
    expect(openMock).toHaveBeenCalledWith({
      directory: true,
      multiple: false,
      title: "Pick Workspace",
    });
  });
});
