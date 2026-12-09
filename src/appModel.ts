import packageJson from "../package.json";
import type {
  ItemDraft,
  LaunchSchedule,
  LauncherData,
  LauncherItem,
  TargetType,
} from "./types";
import { DEFAULT_DAILY_TIME, normalizeLaunchSchedule } from "./utils";

export const COLORS = [
  "#2f80ed",
  "#27ae60",
  "#f2994a",
  "#eb5757",
  "#9b51e0",
  "#00a3a3",
];
export const APP_VERSION = packageJson.version.replace(/\.0$/, "");
export const UPDATE_CHECK_FEEDBACK_MS = 350;
export const DEFAULT_HOTKEY = "Alt+R";
export const INTERVAL_PRESETS = [5, 15, 30, 60];

export const emptyDraft: ItemDraft = {
  name: "",
  path: "",
  args: "",
  targetType: "program",
  categoryId: "default",
};

export interface MemoDraft {
  id?: string;
  name: string;
  content: string;
  path?: string;
  categoryId: string;
  parentId: string | null;
  lockCategory: boolean;
  createdAt?: string;
}

export interface FolderDraft {
  id?: string;
  name: string;
  path?: string;
  categoryId: string;
  parentId: string | null;
  lockCategory: boolean;
  createdAt?: string;
}

export interface DeleteConfirmation {
  kind: "category" | "node";
  targetId: string;
  title: string;
  description: string;
}

export interface CardContextMenuState {
  item: LauncherItem;
  x: number;
  y: number;
}

export interface CreateMenuState {
  x: number;
  y: number;
  launcherMode: "launcher" | "shortcut";
}

export interface ScheduleDraft extends LaunchSchedule {
  itemId: string;
}

export function newId(prefix: string) {
  return `${prefix}-${crypto.randomUUID?.() ?? `${Date.now()}-${Math.random().toString(16).slice(2)}`}`;
}

export function localMemoTitle(now = new Date()) {
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())} ${pad(now.getHours())}-${pad(now.getMinutes())}-${pad(now.getSeconds())}`;
}

export function nextAvailableScheduleTime(times: string[]) {
  const existing = new Set(times);
  for (const candidate of ["08:00", "12:00", "18:00", "20:30"]) {
    if (!existing.has(candidate)) return candidate;
  }
  for (let minute = 0; minute < 24 * 60; minute += 15) {
    const candidate = `${String(Math.floor(minute / 60)).padStart(2, "0")}:${String(minute % 60).padStart(2, "0")}`;
    if (!existing.has(candidate)) return candidate;
  }
  return DEFAULT_DAILY_TIME;
}

export function defaultData(): LauncherData {
  return {
    version: 2,
    categories: [{ id: "default", name: "Common", color: "#2f80ed", order: 0 }],
    items: [],
    settings: {
      hotkey: DEFAULT_HOTKEY,
      closeToTray: true,
      autoStart: false,
      startMinimizedToTray: true,
      idlePowerSavingEnabled: false,
      idlePowerSavingMinutes: 10,
      autoHideAfterLaunch: true,
      autoHideOnBlur: false,
      autoSortByLaunchCount: true,
      showCardMeta: true,
      launchMode: "single",
      theme: "light",
      language: "en",
      defaultMemoCategoryId: "default",
    },
  };
}

export function normalizeData(data: LauncherData): LauncherData {
  const defaults = defaultData();
  const categories = data.categories.length
    ? data.categories
    : defaults.categories;
  const defaultMemoCategoryId = categories.some(
    (category) => category.id === data.settings.defaultMemoCategoryId,
  )
    ? data.settings.defaultMemoCategoryId
    : (categories[0]?.id ?? "default");

  return {
    ...data,
    version: 2,
    categories,
    items: data.items.map((item) => ({
      ...item,
      kind: item.kind ?? "launcher",
      autoStart: item.autoStart ?? false,
      parentId: item.parentId ?? null,
      args: item.args ?? "",
      targetType:
        (item.kind ?? "launcher") === "launcher" &&
        isInternetShortcutPath(item.path)
          ? "shortcut"
          : (item.targetType ?? "program"),
      schedule: item.schedule
        ? normalizeLaunchSchedule(item.schedule)
        : undefined,
    })),
    settings: {
      ...defaults.settings,
      ...data.settings,
      idlePowerSavingMinutes: Math.min(
        1440,
        Math.max(1, Math.floor(data.settings.idlePowerSavingMinutes ?? 10)),
      ),
      language: data.settings.language === "zh" ? "zh" : "en",
      defaultMemoCategoryId,
    },
  };
}

export function inferName(path: string) {
  const clean = path.replace(/[\\/]+$/, "");
  const file = clean.split(/[\\/]/).pop() ?? "";
  return file.replace(/\.(exe|lnk|link|url)$/i, "") || "新启动项";
}

export function isShortcutPath(path: string) {
  return !isUrlPath(path) && /\.(lnk|link|url)$/i.test(path.trim());
}

export function isUrlPath(path: string) {
  return /^https?:\/\//i.test(path.trim());
}

export function isInternetShortcutPath(path: string) {
  return !isUrlPath(path) && /\.url$/i.test(path.trim());
}

export function isImageIconPath(path: string) {
  return /\.(png|jpe?g|ico)$/i.test(path);
}

export function isExtractableIconPath(path: string) {
  return /\.(exe|lnk|link)$/i.test(path);
}

export function inferType(path: string): TargetType {
  if (isUrlPath(path)) return "url";
  if (isInternetShortcutPath(path)) return "shortcut";
  if (isShortcutPath(path)) return "shortcut";
  if (/\.exe$/i.test(path)) return "program";
  return "folder";
}

export function targetLabel(targetType?: TargetType) {
  if (targetType === "url") return "网址";
  if (targetType === "folder") return "文件夹";
  if (targetType === "shortcut") return "快捷方式";
  return "程序";
}

export function isWorkspaceFolder(
  item: LauncherItem | undefined,
): item is LauncherItem & { kind: "workspaceFolder" } {
  return item?.kind === "workspaceFolder";
}

export function itemLabel(item: LauncherItem) {
  if (item.kind === "memo") return "备忘录";
  if (item.kind === "workspaceFolder") return "应用文件夹";
  return targetLabel(item.targetType);
}

export function replacePathPrefix(
  path: string,
  oldPrefix: string,
  newPrefix: string,
) {
  const normalizedPath = path.replace(/\//g, "\\");
  const normalizedOld = oldPrefix.replace(/\//g, "\\").replace(/\\+$/, "");
  const normalizedNew = newPrefix.replace(/\//g, "\\").replace(/\\+$/, "");
  if (normalizedPath.toLowerCase() === normalizedOld.toLowerCase())
    return normalizedNew;
  const withSeparator = `${normalizedOld}\\`;
  if (normalizedPath.toLowerCase().startsWith(withSeparator.toLowerCase())) {
    return `${normalizedNew}${normalizedPath.slice(normalizedOld.length)}`;
  }
  return path;
}
