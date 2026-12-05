import { AgentPanel } from "./AgentPanel";
import { House, Activity, Settings, ScrollText, Bot, Globe } from "lucide-react";
import { useRemoteAccess } from "./useRemoteAccess";
import { RemoteApprovalDialog } from "./RemoteApprovalDialog";
import { Button } from "@/components/ui/button";
import { lazy, Suspense, useEffect, useState } from "react";
import { toast } from "sonner";
import { listen } from "@tauri-apps/api/event";
import { ProjectPanel } from "./ProjectPanel";
import { useAppController } from "./app/useAppController";
import { api } from "./api";
import { appVersion } from "./appVersion";
import type { ServerStatus } from "./types";

const StatusPage = lazy(() => import("./features/status/StatusPage"));
const SettingsPage = lazy(() => import("./features/settings/SettingsPage"));
const RemoteAccessPage = lazy(() => import("./RemoteAccessPage"));
const McpLogs = lazy(() => import("./McpLogs").then(module => ({ default: module.McpLogs })));

const appLogo = new URL("../src-tauri/icons/128x128.png", import.meta.url).href;

const serviceStatusCopy: Record<ServerStatus, string> = {
  stopped: "已停止",
  starting: "启动中",
  running: "运行中",
  error: "启动失败",
};

function formatCpuPercent(value: number | null | undefined) {
  return typeof value === "number" && Number.isFinite(value)
    ? `${value.toFixed(1)}%`
    : "—";
}

function formatMemoryBytes(value: number | null | undefined) {
  if (typeof value !== "number" || !Number.isFinite(value) || value < 0) return "—";
  const megabytes = value / (1024 * 1024);
  if (megabytes >= 1024) return `${(megabytes / 1024).toFixed(1)} GB`;
  return `${megabytes.toFixed(megabytes < 10 ? 1 : 0)} MB`;
}

function App() {
  const [tab, setTab] = useState<"console" | "serena" | "settings" | "logs" | "agent" | "task" | "remote">("console");
  const remote = useRemoteAccess();
  const [projectNavigation, setProjectNavigation] = useState<HTMLDivElement | null>(null);
  const controller = useAppController(tab === "serena");
  const { state, brokerController } = controller;
  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;
    void listen<unknown>("tray:navigate", (event) => {
      if (event.payload === "agent" || event.payload === "remote") {
        setTab(event.payload);
      }
    })
      .then((remove) => {
        if (active) unlisten = remove;
        else remove();
      })
      // 非 Tauri 预览或测试环境没有事件运行时；导航增强失败不阻断主界面。
      .catch(() => undefined);
    return () => {
      active = false;
      unlisten?.();
    };
  }, []);
  if (!state) {
    return (
      <main className="boot-screen">
        <img className="boot-mark" src={appLogo} alt="Serena Desktop" />
        <p>正在读取本机 Serena 状态…</p>
      </main>
    );
  }

  const setMcpRunning = (enabled: boolean) => {
    brokerController.perform(
      "更新连接入口",
      () => api.setBroker(enabled, state.config.broker.port, state.config.broker.allowLan),
      enabled ? "MCP 连接入口已启用" : "MCP 连接入口已停止",
    );
  };
  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="brand">
          <img className="brand-mark" src={appLogo} alt="" />
          <span>SerenaDesktop <small className="brand-version">{appVersion}</small></span>
        </div>
        <nav aria-label="主导航">
          <Button
            variant={tab === "console" ? "secondary" : "ghost"}
            className="justify-start"
            aria-current={tab === "console" ? "page" : undefined}
            onClick={() => setTab("console")}
          >
            <House aria-hidden="true" />首页
          </Button>
          <Button
            variant={tab === "serena" ? "secondary" : "ghost"}
            className="justify-start"
            aria-current={tab === "serena" ? "page" : undefined}
            onClick={() => setTab("serena")}
          >
            <Activity aria-hidden="true" />服务状态
          </Button>
          <Button
            variant={tab === "agent" ? "secondary" : "ghost"}
            className="justify-start"
            aria-current={tab === "agent" ? "page" : undefined}
            onClick={() => setTab("agent")}
          >
            <Bot aria-hidden="true" />Agent 管理
          </Button>
          <Button
            variant={tab === "logs" ? "secondary" : "ghost"}
            className="justify-start"
            aria-current={tab === "logs" ? "page" : undefined}
            onClick={() => setTab("logs")}
          >
            <ScrollText aria-hidden="true" />日志终端
          </Button>
          <Button className="justify-start" aria-current={tab === "remote" ? "page" : undefined} variant={tab === "remote" ? "secondary" : "ghost"} onClick={() => setTab("remote")}><Globe aria-hidden="true" />远程访问</Button>
          <Button
            variant={tab === "settings" ? "secondary" : "ghost"}
            className="justify-start"
            aria-current={tab === "settings" ? "page" : undefined}
            onClick={() => setTab("settings")}
          >
            <Settings aria-hidden="true" />设置
          </Button>
        </nav>
        <div className="project-navigation-slot" ref={setProjectNavigation} />
      </aside>

      <main className={`workspace ${tab === "logs" ? "workspace-logs" : ""}`}>
        <Suspense fallback={<p role="status">正在加载页面…</p>}>
        {tab === "console" ? (
          <section className="console-page">
            <ProjectPanel
              state={state}
              controller={brokerController}
              onSettings={() => setTab("settings")}
              onRemote={() => setTab("remote")}
              onSerena={() => setTab("serena")}
              onSelectWorkspace={controller.selectWorkspace}
              onCopied={() => {
                toast.success("复制成功");
              }}
            />
          </section>
        ) : tab === "remote" ? (
          <RemoteAccessPage controller={remote} port={state.config.broker.port} allowLan={state.config.broker.allowLan} mcpRunning={brokerController.broker?.running ?? null} mcpStartedAt={brokerController.broker?.startedAt ?? null} mcpBusy={!!brokerController.busy} onSetMcpRunning={setMcpRunning} onSettings={() => setTab("settings")} />
        ) : tab === "serena" ? (
          <StatusPage {...controller} state={state} />
        ) : tab === "agent" || tab === "task" ? (
          null
        ) : tab === "logs" ? (
          <McpLogs />
        ) : (
          <SettingsPage {...controller} state={state} />
        )}
        </Suspense>
        <div hidden={tab !== "agent" && tab !== "task"}><AgentPanel active={tab === "agent" || tab === "task"} detailView={tab === "task"} sidebarContainer={projectNavigation} onShowTask={() => setTab("task")} onShowAgent={() => setTab("agent")} workspace={state.desktopSelectedWorkspace} workspaces={state.config.workspaces} onSelectWorkspace={() => setTab("console")} onWorkspaceRename={(id, name) => brokerController.perform("重命名工作区", () => api.workspaceRename(id, name), "工作区名称已更新。")} onWorkspaceRemove={(id) => brokerController.perform("删除工作区", () => api.workspaceRemove(id), "工作区已删除。")} /></div>
        <RemoteApprovalDialog controller={remote} />
      </main>

      <footer>
        <span className="footer-runtime" aria-label={`Serena 服务状态：${serviceStatusCopy[state.serverStatus]}，端口：${state.activePort}`}>
          <span className={`footer-status status-${state.serverStatus}`}>
            <span className="footer-status-label">服务状态</span>
            <i aria-hidden="true" />
            <span className="footer-status-value">{serviceStatusCopy[state.serverStatus]}</span>
          </span>
          <span className="footer-port mono">端口：{state.activePort}</span>
        </span>
        <span className="footer-metrics mono" aria-label="SerenaDesktop 进程资源">
          <span>PID: {state.processMetrics?.pid ?? "—"}</span>
          <span>CPU: {formatCpuPercent(state.processMetrics?.cpuPercent)}</span>
          <span>内存: {formatMemoryBytes(state.processMetrics?.memoryBytes)}</span>
        </span>
      </footer>
    </div>
  );
}

export default App;
