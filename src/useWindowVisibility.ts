import { useEffect, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

/** 合并文档与原生窗口可见性，让后台列表停止查询并在恢复时立即刷新。 */
export function useWindowVisibility() {
  const [documentVisible, setDocumentVisible] = useState(() => document.visibilityState !== "hidden");
  const [nativeVisible, setNativeVisible] = useState(true);

  useEffect(() => {
    const updateDocument = () => setDocumentVisible(document.visibilityState !== "hidden");
    document.addEventListener("visibilitychange", updateDocument);
    if (!isTauri()) return () => document.removeEventListener("visibilitychange", updateDocument);

    let disposed = false;
    let revision = 0;
    let unlisten: (() => void) | undefined;
    void listen<boolean>("desktop:visibility", event => {
      if (disposed || typeof event.payload !== "boolean") return;
      revision++;
      setNativeVisible(event.payload);
    }).then(async remove => {
      if (disposed) { remove(); return; }
      unlisten = remove;
      const observedRevision = revision;
      const currentWindow = getCurrentWindow();
      const [visible, minimized] = await Promise.all([currentWindow.isVisible(), currentWindow.isMinimized()]);
      // 初始状态查询不能覆盖较晚到达的隐藏或恢复事件。
      if (!disposed && observedRevision === revision) setNativeVisible(visible && !minimized);
    }).catch(() => {
      // 窗口查询不可用时继续遵守文档可见性，不阻断用户读取列表。
    });
    return () => {
      disposed = true;
      unlisten?.();
      document.removeEventListener("visibilitychange", updateDocument);
    };
  }, []);

  return documentVisible && nativeVisible;
}
