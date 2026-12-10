import {
  DndContext,
  type DragEndEvent,
  KeyboardSensor,
  PointerSensor,
  closestCenter,
  useSensor,
  useSensors,
} from "@dnd-kit/core";
import {
  SortableContext,
  arrayMove,
  rectSortingStrategy,
  sortableKeyboardCoordinates,
} from "@dnd-kit/sortable";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  ChevronRight,
  Grid2X2,
  Link2,
  MousePointer2,
  Plus,
  Search,
  StickyNote,
} from "lucide-react";
import {
  type MouseEvent as ReactMouseEvent,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  COLORS,
  CardContextMenuState,
  CreateMenuState,
  DEFAULT_HOTKEY,
  DeleteConfirmation,
  FolderDraft,
  MemoDraft,
  ScheduleDraft,
  defaultData,
  emptyDraft,
  inferName,
  inferType,
  isExtractableIconPath,
  isImageIconPath,
  isShortcutPath,
  isUrlPath,
  isWorkspaceFolder,
  localMemoTitle,
  newId,
  normalizeData,
  replacePathPrefix,
} from "./appModel";
import {
  CardContextMenu,
  CreateMenu,
  DeleteConfirmModal,
  FolderModal,
  ItemModal,
  MemoModal,
  ScheduleModal,
  SettingsModal,
  SidebarCategoryList,
  SortableAppCard,
  WindowTitlebar,
} from "./components";
import { usePersistence } from "./hooks/usePersistence";
import { useWindowBehavior } from "./hooks/useWindowBehavior";
import { Localized, useTranslation } from "./i18n";
import { buildSearchKey, matchesSearch } from "./search";
import {
  backupShortcut,
  chooseIcon,
  chooseTarget,
  createWorkspaceFolder,
  createWorkspaceShortcut,
  extractIcon,
  getPowerSaving,
  hideMainWindow,
  launchTarget,
  loadData,
  moveWorkspaceFile,
  openProgramInExplorer,
  openProgramInTerminal,
  readMemo,
  recycleWorkspacePath,
  renameWorkspaceFolder,
  resolveTarget,
  revealDataDir,
  saveMemo,
  setPowerSaving,
  storeIcon,
} from "./tauri";
import type {
  Category,
  ItemDraft,
  Language,
  LaunchMode,
  LauncherData,
  LauncherItem,
  PowerSavingStatus,
  TargetType,
} from "./types";
import { isLauncher, normalizeLaunchSchedule } from "./utils";
import {
  collectDescendantIds,
  indexItems,
  launcherIdentity,
} from "./workspace";

export default function App() {
  const [data, setData] = useState<LauncherData>(defaultData);
  const [dataPath, setDataPath] = useState("");
  const [status, setStatus] = useState("正在读取启动器数据...");
  const [query, setQuery] = useState("");
  const [selectedCategory, setSelectedCategory] = useState("all");
  const [currentFolderId, setCurrentFolderId] = useState<string | null>(null);
  const [draft, setDraft] = useState<ItemDraft | null>(null);
  const [memoDraft, setMemoDraft] = useState<MemoDraft | null>(null);
  const [folderDraft, setFolderDraft] = useState<FolderDraft | null>(null);
  const [deleteConfirmation, setDeleteConfirmation] =
    useState<DeleteConfirmation | null>(null);
  const [cardContextMenu, setCardContextMenu] =
    useState<CardContextMenuState | null>(null);
  const [createMenu, setCreateMenu] = useState<CreateMenuState | null>(null);
  const [scheduleDraft, setScheduleDraft] = useState<ScheduleDraft | null>(
    null,
  );
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [languagePreview, setLanguagePreview] = useState<Language | null>(null);
  const [writable, setWritable] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [dragActive, setDragActive] = useState(false);
  const [powerSaving, setPowerSavingState] = useState(false);
  const [powerPlanOnly, setPowerPlanOnly] = useState(false);
  const [powerRefreshStatus, setPowerRefreshStatus] =
    useState<PowerSavingStatus | null>(null);
  const [powerUnavailable, setPowerUnavailable] = useState<string | null>(null);
  const [powerSavingBusy, setPowerSavingBusy] = useState(false);
  const powerSavingInFlight = useRef(false);
  const mutationInFlight = useRef(false);
  const draftRef = useRef(draft);
  draftRef.current = draft;
  const targetRequest = useRef(0);
  const iconRequest = useRef(0);
  const memoReadRequest = useRef(0);
  const t = useTranslation(languagePreview ?? data.settings.language ?? "en");
  const persistence = usePersistence(
    data,
    loaded && writable,
    setStatus,
    () => mutationInFlight.current,
  );
  const saving = persistence.saving;
  const modalOpen = Boolean(
    draft ||
    memoDraft ||
    folderDraft ||
    deleteConfirmation ||
    settingsOpen ||
    scheduleDraft,
  );
  const searchInputRef = useRef<HTMLInputElement>(null);
  const dropHandlerRef = useRef<((paths: string[]) => void) | null>(null);
  const lastSavedWindowSize = useRef<
    { width: number; height: number } | undefined
  >(undefined);
  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 8 } }),
    useSensor(KeyboardSensor, {
      coordinateGetter: sortableKeyboardCoordinates,
    }),
  );

  const categories = useMemo(
    () => [...data.categories].sort((a, b) => a.order - b.order),
    [data.categories],
  );
  const itemIndex = useMemo(() => indexItems(data.items), [data.items]);
  const categoryIndex = useMemo(
    () => new Map(categories.map((category) => [category.id, category])),
    [categories],
  );
  const currentFolder = useMemo(
    () =>
      data.items.find(
        (item) =>
          item.id === currentFolderId && item.kind === "workspaceFolder",
      ),
    [currentFolderId, data.items],
  );

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    let lastEnabled: boolean | undefined;
    const refresh = () => {
      void getPowerSaving()
        .then((value) => {
          if (!disposed) {
            lastEnabled = value.enabled;
            setPowerSavingState(value.enabled);
            setPowerPlanOnly(value.planOnly);
            setPowerRefreshStatus(value);
            setPowerUnavailable(value.unavailable);
          }
        })
        .catch((error) => {
          if (!disposed) setPowerUnavailable(String(error));
        });
    };
    if ("__TAURI_INTERNALS__" in window) {
      void listen<PowerSavingStatus>("power-saving-changed", (event) => {
        if (!disposed) {
          const value = event.payload;
          const wasEnabled = lastEnabled;
          lastEnabled = value.enabled;
          setPowerSavingState(value.enabled);
          setPowerPlanOnly(value.planOnly);
          setPowerRefreshStatus(value);
          setPowerUnavailable(value.unavailable);
          if (value.enabled && value.planOnly)
            setStatus("系统节能不可用，已切换为节能电源计划");
          else if (value.refreshPendingCount > 0)
            setStatus("部分屏幕刷新率尚未恢复，请查看叶子提示");
          else if (value.unavailable)
            setStatus("节能不可用，已停止自动尝试；重启应用后重新检测");
          else if (wasEnabled && !value.enabled)
            setStatus("已恢复原电源设置和屏幕刷新率");
        }
      })
        .then((stop) => {
          if (disposed) stop();
          else {
            unlisten = stop;
            refresh();
          }
        })
        .catch(() => refresh());
    } else refresh();
    window.addEventListener("focus", refresh);
    return () => {
      disposed = true;
      unlisten?.();
      window.removeEventListener("focus", refresh);
    };
  }, []);

  async function togglePowerSaving() {
    if (powerSavingInFlight.current) return;
    powerSavingInFlight.current = true;
    setPowerSavingBusy(true);
    setStatus(powerSaving ? "正在恢复原电源设置..." : "正在开启节能模式...");
    try {
      const value = await setPowerSaving(
        !(powerSaving || (powerRefreshStatus?.refreshPendingCount ?? 0) > 0),
      );
      setPowerSavingState(value.enabled);
      setPowerPlanOnly(value.planOnly);
      setPowerRefreshStatus(value);
      setPowerUnavailable(value.unavailable);
      setStatus(
        value.enabled
          ? value.planOnly
            ? "系统节能不可用，已切换为节能电源计划"
            : "已开启 Windows 节能模式和节能电源计划"
          : value.refreshPendingCount > 0
            ? "部分屏幕刷新率尚未恢复，请查看叶子提示"
            : "已恢复原电源设置和屏幕刷新率",
      );
    } catch (error) {
      setStatus(`节能切换失败：${String(error)}`);
    } finally {
      powerSavingInFlight.current = false;
      setPowerSavingBusy(false);
    }
  }

  useEffect(() => {
    let disposed = false;
    loadData()
      .then((envelope) => {
        if (disposed) return;
        const nextData = normalizeData(envelope.data);
        persistence.initialize(nextData);
        setWritable(envelope.writable);
        setData(nextData);
        lastSavedWindowSize.current = nextData.settings.windowSize;
        setDataPath(envelope.dataPath);
        setStatus(
          envelope.message ??
            (envelope.writable ? "已准备好" : "数据目录不可写"),
        );
        setLoaded(true);
      })
      .catch((error) => {
        if (disposed) return;
        setLoadError(String(error));
        setStatus(String(error));
      });
    return () => {
      disposed = true;
    };
  }, []);

  useEffect(() => {
    if (!cardContextMenu) return;
    const closeMenu = () => setCardContextMenu(null);
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") closeMenu();
    };
    window.addEventListener("pointerdown", closeMenu);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("resize", closeMenu);
    window.addEventListener("scroll", closeMenu, true);
    return () => {
      window.removeEventListener("pointerdown", closeMenu);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("resize", closeMenu);
      window.removeEventListener("scroll", closeMenu, true);
    };
  }, [cardContextMenu]);

  useEffect(() => {
    if (!createMenu) return;
    const closeMenu = () => setCreateMenu(null);
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") closeMenu();
    };
    window.addEventListener("pointerdown", closeMenu);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("resize", closeMenu);
    window.addEventListener("scroll", closeMenu, true);
    return () => {
      window.removeEventListener("pointerdown", closeMenu);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("resize", closeMenu);
      window.removeEventListener("scroll", closeMenu, true);
    };
  }, [createMenu]);

  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;

    let disposed = false;
    let unlisten: (() => void) | undefined;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (event.payload.type === "enter" || event.payload.type === "over") {
          setDragActive(true);
          return;
        }
        if (event.payload.type === "leave") {
          setDragActive(false);
          return;
        }
        setDragActive(false);
        if (event.payload.paths.length > 0)
          void dropHandlerRef.current?.(event.payload.paths);
      })
      .then((cleanup) => {
        if (disposed) cleanup();
        else unlisten = cleanup;
      })
      .catch((error) => setStatus(`拖动监听失败：${String(error)}`));

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    function isTypingTarget(target: EventTarget | null) {
      if (!(target instanceof HTMLElement)) return false;
      return (
        ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName) ||
        target.isContentEditable
      );
    }

    function handleKeyDown(event: KeyboardEvent) {
      if (
        !loaded ||
        !writable ||
        mutationInFlight.current ||
        modalOpen ||
        event.ctrlKey ||
        event.metaKey ||
        event.altKey
      )
        return;
      if (isTypingTarget(event.target)) return;

      if (event.key.length === 1 && /[\p{L}\p{N}]/u.test(event.key)) {
        event.preventDefault();
        setQuery((current) => `${current}${event.key}`);
        requestAnimationFrame(() => searchInputRef.current?.focus());
        return;
      }
      if (event.key === "Backspace" && query) {
        event.preventDefault();
        setQuery((current) => current.slice(0, -1));
        requestAnimationFrame(() => searchInputRef.current?.focus());
        return;
      }
      if (event.key === "Escape" && query) {
        event.preventDefault();
        setQuery("");
        requestAnimationFrame(() => searchInputRef.current?.focus());
      }
    }

    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [loaded, writable, modalOpen, query]);

  const visibleItems = useMemo(() => {
    const searching = Boolean(query.trim());
    const scoped = data.items
      .filter((item) => {
        if (searching) return matchesSearch(item.name, item.searchKey, query);
        if (currentFolder) return item.parentId === currentFolder.id;
        return (
          item.parentId == null &&
          (selectedCategory === "all" || item.categoryId === selectedCategory)
        );
      })
      .sort((a, b) => {
        if (data.settings.autoSortByLaunchCount) {
          return (
            (b.launchCount ?? 0) - (a.launchCount ?? 0) ||
            a.order - b.order ||
            a.name.localeCompare(b.name, "zh-Hans-CN")
          );
        }
        return a.order - b.order || a.name.localeCompare(b.name, "zh-Hans-CN");
      });
    return scoped;
  }, [
    currentFolder,
    data.items,
    data.settings.autoSortByLaunchCount,
    query,
    selectedCategory,
  ]);

  const categoryCounts = useMemo(() => {
    const counts = new Map<string, number>();
    for (const item of data.items)
      counts.set(item.categoryId, (counts.get(item.categoryId) ?? 0) + 1);
    return counts;
  }, [data.items]);

  const breadcrumbs = useMemo(() => {
    const chain: LauncherItem[] = [];
    const seen = new Set<string>();
    let folder = currentFolder;
    while (folder && !seen.has(folder.id)) {
      chain.unshift(folder);
      seen.add(folder.id);
      folder = folder.parentId
        ? itemIndex.byId.get(folder.parentId)
        : undefined;
    }
    return chain;
  }, [currentFolder, itemIndex]);

  function selectedCategoryId() {
    if (currentFolder) return currentFolder.categoryId;
    if (selectedCategory !== "all") return selectedCategory;
    return categories[0]?.id ?? "default";
  }

  const dataRef = useRef(data);
  dataRef.current = data;
  const persist = useCallback(
    (updater: (value: LauncherData) => LauncherData) => {
      const previous = dataRef.current;
      const next = updater(previous);
      dataRef.current = next;
      setData(next);
      const result = persistence.commit(next);
      void result.catch((error) => {
        if (dataRef.current === next) {
          dataRef.current = previous;
          setData(previous);
        }
        setStatus(`保存失败：${String(error)}`);
      });
      return result;
    },
    [persistence.commit],
  );

  function toggleTheme() {
    const theme = data.settings.theme === "light" ? "dark" : "light";
    persist((current) => ({
      ...current,
      settings: { ...current.settings, theme },
    }));
    setStatus(theme === "dark" ? "已切换为深色模式" : "已切换为浅色模式");
  }

  function selectCategory(id: string) {
    setQuery("");
    setCurrentFolderId(null);
    setSelectedCategory(id);
    requestAnimationFrame(() => searchInputRef.current?.focus());
  }

  const enterFolder = useCallback((folder: LauncherItem) => {
    setQuery("");
    setCurrentFolderId(folder.id);
    setSelectedCategory(folder.categoryId);
  }, []);

  function reorderVisibleItems(activeId: string, overId: string) {
    const oldIndex = visibleItems.findIndex((item) => item.id === activeId);
    const newIndex = visibleItems.findIndex((item) => item.id === overId);
    if (oldIndex < 0 || newIndex < 0) return;
    const orderMap = new Map(
      arrayMove(visibleItems, oldIndex, newIndex).map((item, order) => [
        item.id,
        order,
      ]),
    );
    persist((current) => ({
      ...current,
      items: current.items.map((item) =>
        orderMap.has(item.id)
          ? { ...item, order: orderMap.get(item.id) ?? item.order }
          : item,
      ),
    }));
  }

  async function moveNodeIntoFolder(
    source: LauncherItem,
    destination: LauncherItem,
  ) {
    if (mutationInFlight.current) return;
    mutationInFlight.current = true;
    try {
      if (!isWorkspaceFolder(destination) || source.kind === "workspaceFolder")
        return;
      try {
        let result;
        if (source.kind === "memo") {
          result = await moveWorkspaceFile(source.path, destination.path);
        } else if (isLauncher(source)) {
          result = await createWorkspaceShortcut(
            source.shortcutPath ?? source.path,
            source.args,
            destination.path,
            source.name,
          );
        } else {
          return;
        }

        const now = new Date().toISOString();
        await persist((current) => ({
          ...current,
          items: current.items.map((item) => {
            if (item.id !== source.id) return item;
            if (item.kind === "launcher") {
              return {
                ...item,
                path: result.path,
                args: "",
                targetType: "shortcut",
                shortcutPath: undefined,
                parentId: destination.id,
                categoryId: destination.categoryId,
                searchKey: buildSearchKey(item.name, result.path),
                updatedAt: now,
              };
            }
            return {
              ...item,
              path: result.path,
              parentId: destination.id,
              categoryId: destination.categoryId,
              updatedAt: now,
            };
          }),
        }));
        if (isLauncher(source) && source.targetType !== "url")
          void fillExtractedIcon(result.path, source.id);
        setStatus(`已移入「${destination.name}」`);
      } catch (error) {
        setStatus(`移动失败：${String(error)}`);
      }
    } finally {
      mutationInFlight.current = false;
    }
  }

  function handleItemDragEnd(event: DragEndEvent) {
    const activeId = String(event.active.id);
    const rawOverId = event.over ? String(event.over.id) : "";
    const overId = rawOverId.startsWith("folder-drop-")
      ? rawOverId.slice("folder-drop-".length)
      : rawOverId;
    if (!overId || activeId === overId) return;
    const source = data.items.find((item) => item.id === activeId);
    const destination = data.items.find((item) => item.id === overId);
    if (!source || !destination) return;

    if (
      destination.kind === "workspaceFolder" &&
      source.kind !== "workspaceFolder"
    ) {
      void moveNodeIntoFolder(source, destination);
      return;
    }
    if (query.trim() || data.settings.autoSortByLaunchCount) return;
    if ((source.parentId ?? null) !== (destination.parentId ?? null)) return;
    reorderVisibleItems(activeId, overId);
  }

  function reorderCategories(activeId: string, overId: string) {
    const oldIndex = categories.findIndex(
      (category) => category.id === activeId,
    );
    const newIndex = categories.findIndex((category) => category.id === overId);
    if (oldIndex < 0 || newIndex < 0) return;
    const reordered = arrayMove(categories, oldIndex, newIndex).map(
      (category, order) => ({ ...category, order }),
    );
    const reorderedById = new Map(
      reordered.map((category) => [category.id, category]),
    );
    persist((current) => ({
      ...current,
      categories: current.categories.map(
        (category) => reorderedById.get(category.id) ?? category,
      ),
    }));
  }

  async function importTarget(path: string) {
    const resolved = await resolveTarget(path);
    return {
      displayName: inferName(isShortcutPath(path) ? path : resolved.path),
      path: resolved.path,
      args: resolved.args,
      targetType: resolved.targetType,
    };
  }

  function instantDraftFromPath(path: string): ItemDraft {
    return {
      ...emptyDraft,
      name: inferName(path),
      path,
      targetType: inferType(path),
      sourceShortcutPath: isShortcutPath(path) ? path : undefined,
      categoryId: selectedCategoryId(),
      parentId: currentFolder?.id ?? null,
    };
  }

  async function hydrateDraftFromPath(originalPath: string) {
    try {
      setStatus("正在解析目标...");
      const imported = await importTarget(originalPath);
      const placeholderName = inferName(originalPath);
      setDraft((current) => {
        if (!current || current.path !== originalPath) return current;
        return {
          ...current,
          name:
            current.name === placeholderName
              ? imported.displayName
              : current.name,
          path: imported.path,
          args: current.args || imported.args,
          targetType: imported.targetType,
        };
      });
      setStatus("目标已解析，请确认后保存");
    } catch (error) {
      setStatus(`目标解析失败，已保留原始路径：${String(error)}`);
    }
  }

  async function fillExtractedIcon(path: string, itemId: string) {
    try {
      const iconPath = (await extractIcon(path, itemId)) ?? undefined;
      if (!iconPath) return;
      setData((current) => ({
        ...current,
        items: current.items.map((item) =>
          item.id === itemId && item.kind === "launcher" && !item.iconPath
            ? { ...item, iconPath, updatedAt: new Date().toISOString() }
            : item,
        ),
      }));
    } catch {
      // Icon extraction is best-effort and should never block adding an item.
    }
  }

  async function hydrateItemFromPath(originalPath: string, itemId: string) {
    try {
      const imported = await importTarget(originalPath);
      const sourceShortcutPath = isShortcutPath(originalPath)
        ? originalPath
        : undefined;
      const duplicateBeforeBackup = data.items.some(
        (item) =>
          item.id !== itemId &&
          item.kind === "launcher" &&
          launcherIdentity(item.path, item.args) ===
            launcherIdentity(imported.path, imported.args),
      );
      if (duplicateBeforeBackup) {
        setData((current) => ({
          ...current,
          items: current.items.filter((item) => item.id !== itemId),
        }));
        return;
      }
      const shortcutPath = sourceShortcutPath
        ? (await backupShortcut(sourceShortcutPath, imported.displayName)).path
        : undefined;
      let shouldExtractIcon = false;
      setData((current) => {
        const duplicate = current.items.some(
          (item) =>
            item.id !== itemId &&
            item.kind === "launcher" &&
            item.path.toLowerCase() === imported.path.toLowerCase(),
        );
        if (duplicate)
          return {
            ...current,
            items: current.items.filter((item) => item.id !== itemId),
          };
        shouldExtractIcon = true;
        return {
          ...current,
          items: current.items.map((item) =>
            item.id === itemId && item.kind === "launcher"
              ? {
                  ...item,
                  name:
                    item.name === inferName(originalPath)
                      ? imported.displayName
                      : item.name,
                  path: imported.path,
                  args: item.args || imported.args,
                  targetType: imported.targetType,
                  shortcutPath,
                  searchKey: buildSearchKey(
                    imported.displayName,
                    `${imported.path} ${imported.args}`,
                  ),
                  updatedAt: new Date().toISOString(),
                }
              : item,
          ),
        };
      });
      if (shouldExtractIcon) void fillExtractedIcon(imported.path, itemId);
    } catch {
      void fillExtractedIcon(originalPath, itemId);
    }
  }

  async function addDroppedPaths(paths: string[]) {
    const uniquePaths = [
      ...new Set(paths.map((path) => path.trim()).filter(Boolean)),
    ];
    if (!uniquePaths.length) return;

    if (uniquePaths.length === 1) {
      const path = uniquePaths[0];
      try {
        setStatus("正在解析拖入目标...");
        const imported = await importTarget(path);
        setDraft({
          ...emptyDraft,
          name: imported.displayName,
          path: imported.path,
          args: imported.args,
          targetType: imported.targetType,
          sourceShortcutPath: isShortcutPath(path) ? path : undefined,
          categoryId: selectedCategoryId(),
          parentId: currentFolder?.id ?? null,
        });
        setStatus("已读取实际目标，请确认后保存");
      } catch {
        setDraft(instantDraftFromPath(path));
        setStatus("已读取拖入目标，请确认后保存");
        void hydrateDraftFromPath(path);
      }
      return;
    }

    const existing = new Set(
      data.items
        .filter((item) => item.kind === "launcher")
        .map((item) => launcherIdentity(item.path, item.args)),
    );
    const now = new Date().toISOString();
    const categoryId = selectedCategoryId();
    const additions: LauncherItem[] = [];
    for (const path of uniquePaths) {
      if (existing.has(launcherIdentity(path))) continue;
      existing.add(launcherIdentity(path));
      const id = newId("item");
      const name = inferName(path);
      additions.push({
        id,
        kind: "launcher",
        name,
        path,
        args: "",
        targetType: inferType(path),
        categoryId,
        parentId: currentFolder?.id ?? null,
        iconPath: undefined,
        searchKey: buildSearchKey(name, path),
        order: data.items.length + additions.length,
        launchCount: 0,
        createdAt: now,
        updatedAt: now,
      });
    }
    if (!additions.length) {
      setStatus("拖入的目标已存在");
      return;
    }
    persist((current) => ({
      ...current,
      items: [...current.items, ...additions],
    }));
    setStatus(`已添加 ${additions.length} 个拖入目标，正在后台解析`);
    void (async () => {
      for (const item of additions) {
        if (currentFolder) {
          try {
            const result = await createWorkspaceShortcut(
              item.path,
              item.args ?? "",
              currentFolder.path,
              item.name,
            );
            persist((current) => ({
              ...current,
              items: current.items.map((node) =>
                node.id === item.id
                  ? {
                      ...node,
                      path: result.path,
                      targetType: "shortcut",
                      searchKey: buildSearchKey(node.name, result.path),
                    }
                  : node,
              ),
            }));
            await fillExtractedIcon(result.path, item.id);
          } catch (error) {
            setStatus(`导入失败：${String(error)}`);
          }
        } else await hydrateItemFromPath(item.path, item.id);
      }
    })();
  }

  dropHandlerRef.current = loaded && writable ? addDroppedPaths : null;

  function addCategory(name: string) {
    const trimmed = name.trim();
    if (!trimmed) return;
    const category: Category = {
      id: newId("cat"),
      name: trimmed,
      color: COLORS[data.categories.length % COLORS.length],
      order: data.categories.length,
    };
    persist((current) => ({
      ...current,
      categories: [...current.categories, category],
    }));
    selectCategory(category.id);
    setStatus("已新建分组");
  }

  function renameCategory(id: string, name: string) {
    const trimmed = name.trim();
    if (!trimmed) {
      setStatus("分组名称不能为空");
      return;
    }
    persist((current) => ({
      ...current,
      categories: current.categories.map((category) =>
        category.id === id ? { ...category, name: trimmed } : category,
      ),
    }));
    setStatus("分组名称已更新");
  }

  function requestDeleteCategory(id: string) {
    if (data.categories.length <= 1) {
      setStatus("至少保留一个分组");
      return;
    }
    const category = categories.find((value) => value.id === id);
    if (!category) return;
    const itemCount = data.items.filter(
      (item) => item.categoryId === id,
    ).length;
    setDeleteConfirmation({
      kind: "category",
      targetId: id,
      title: "删除分组",
      description: `删除「${category.name}」后，其中 ${itemCount} 项内容将移入「全部」。`,
    });
  }

  function deleteCategory(id: string) {
    if (
      data.categories.length <= 1 ||
      !categories.some((category) => category.id === id)
    )
      return;
    const fallback =
      categories.find((category) => category.id !== id)?.id ?? "default";
    persist((current) => ({
      ...current,
      categories: current.categories.filter((category) => category.id !== id),
      items: current.items.map((item) =>
        item.categoryId === id
          ? { ...item, categoryId: "all", updatedAt: new Date().toISOString() }
          : item,
      ),
      settings: {
        ...current.settings,
        defaultMemoCategoryId:
          current.settings.defaultMemoCategoryId === id
            ? fallback
            : current.settings.defaultMemoCategoryId,
      },
    }));
    if (selectedCategory === id) selectCategory("all");
  }

  function openLaunchDraft(item?: LauncherItem) {
    if (item && isLauncher(item)) {
      setDraft({
        id: item.id,
        name: item.name,
        path: item.path,
        args: item.args,
        targetType: item.targetType,
        categoryId: item.categoryId,
        parentId: item.parentId ?? null,
        iconPath: item.iconPath,
        shortcutPath: item.shortcutPath,
      });
      return;
    }
    setDraft({
      ...emptyDraft,
      categoryId: selectedCategoryId(),
      parentId: currentFolder?.id ?? null,
    });
  }

  function openShortcutDraft() {
    setDraft({
      ...emptyDraft,
      targetType: "shortcut",
      categoryId: selectedCategoryId(),
      parentId: currentFolder?.id ?? null,
    });
  }

  function openCreateMenu(
    x: number,
    y: number,
    launcherMode: CreateMenuState["launcherMode"],
  ) {
    const width = 210;
    const height = 120;
    setCardContextMenu(null);
    setCreateMenu({
      x: Math.max(8, Math.min(x, window.innerWidth - width - 8)),
      y: Math.max(8, Math.min(y, window.innerHeight - height - 8)),
      launcherMode,
    });
  }

  function openToolbarCreateMenu(event: ReactMouseEvent<HTMLButtonElement>) {
    const rect = event.currentTarget.getBoundingClientRect();
    openCreateMenu(rect.right - 210, rect.bottom + 8, "launcher");
  }

  async function pickTarget(targetType: TargetType) {
    const request = ++targetRequest.current;
    const original = draftRef.current;
    const path = await chooseTarget(targetType);
    if (
      !path ||
      request !== targetRequest.current ||
      draftRef.current !== original ||
      !original
    )
      return;
    const selected: ItemDraft = {
      ...original,
      name: original.name || inferName(path),
      path,
      targetType: inferType(path),
      sourceShortcutPath: isShortcutPath(path) ? path : undefined,
      shortcutPath: undefined,
    };
    setDraft(selected);
    try {
      const imported = await importTarget(path);
      setDraft((current) =>
        current && current.path === path && request === targetRequest.current
          ? {
              ...current,
              path: imported.path,
              args: current.args || imported.args,
              targetType: imported.targetType,
            }
          : current,
      );
    } catch {
      setStatus("目标解析失败，已保留原始路径");
    }
  }

  async function pickIcon() {
    const original = draftRef.current;
    const request = ++iconRequest.current;
    const path = await chooseIcon();
    if (
      !path ||
      !original ||
      draftRef.current !== original ||
      request !== iconRequest.current
    )
      return;
    try {
      const itemId = draft?.id ?? newId("icon");
      setStatus(isImageIconPath(path) ? "正在保存图标..." : "正在提取图标...");
      const iconPath = await prepareIconPath(path, itemId);
      if (!iconPath) {
        setStatus("没有读取到可用图标");
        return;
      }
      setDraft((current) =>
        current === original && request === iconRequest.current
          ? { ...current, iconPath }
          : current,
      );
      setStatus(isImageIconPath(path) ? "图标已保存到应用目录" : "图标已更新");
    } catch (error) {
      setStatus(`图标处理失败：${String(error)}`);
    }
  }

  async function prepareIconPath(
    iconPath: string | undefined,
    itemId: string,
  ): Promise<string | undefined> {
    const path = iconPath?.trim();
    if (!path) return undefined;
    if (isExtractableIconPath(path)) {
      const source = isShortcutPath(path)
        ? (await resolveTarget(path)).path
        : path;
      const extracted = await extractIcon(source, itemId);
      if (!extracted) throw new Error("没有读取到可用图标");
      return extracted;
    }
    if (!isImageIconPath(path))
      throw new Error("图标仅支持 PNG、JPG、JPEG、ICO、EXE 或快捷方式文件");
    return storeIcon(path, itemId);
  }

  async function submitDraft() {
    if (mutationInFlight.current) return;
    mutationInFlight.current = true;
    try {
      if (!draft?.name.trim() || !draft.path.trim()) {
        setStatus("名称和路径不能为空");
        return;
      }
      if (draft.targetType === "url" && !isUrlPath(draft.path)) {
        setStatus("网址必须以 http:// 或 https:// 开头");
        return;
      }
      const itemId = draft.id ?? newId("item");
      let iconPath: string | undefined;
      try {
        iconPath = await prepareIconPath(draft.iconPath, itemId);
      } catch (error) {
        setStatus(`保存图标失败：${String(error)}`);
        return;
      }
      const now = new Date().toISOString();
      const existing = draft.id
        ? data.items.find(
            (item) => item.id === draft.id && item.kind === "launcher",
          )
        : undefined;
      const parent = draft.parentId
        ? data.items.find(
            (item) =>
              item.id === draft.parentId && item.kind === "workspaceFolder",
          )
        : undefined;
      const parentId = parent?.id ?? null;
      const shouldPlaceInFolder =
        Boolean(parent) ||
        Boolean(existing?.parentId && existing.parentId !== parentId);
      let path = draft.path.trim();
      let args = draft.args.trim();
      let targetType = draft.targetType;
      const sourceShortcutPath =
        draft.sourceShortcutPath ??
        (draft.targetType === "shortcut" && isShortcutPath(path)
          ? path
          : undefined);
      let shortcutPath = existing?.shortcutPath;
      if (shouldPlaceInFolder) {
        try {
          setStatus("正在放入文件夹...");
          const result = await createWorkspaceShortcut(
            sourceShortcutPath ?? path,
            args,
            parent?.path ?? null,
            draft.name.trim(),
            true,
          );
          path = result.path;
          args = "";
          targetType = "shortcut";
          shortcutPath = undefined;
        } catch (error) {
          setStatus(`放入文件夹失败：${String(error)}`);
          return;
        }
      } else if (sourceShortcutPath) {
        try {
          const imported = await importTarget(sourceShortcutPath);
          path = imported.path;
          args = draft.args.trim();
          targetType = imported.targetType;
          shortcutPath = (
            await backupShortcut(sourceShortcutPath, draft.name.trim())
          ).path;
          if (args !== imported.args) shortcutPath = undefined;
        } catch (error) {
          setStatus(`快捷方式备份失败：${String(error)}`);
          return;
        }
      } else if (
        !existing ||
        existing.path !== path ||
        existing.args !== args ||
        existing.targetType !== targetType
      ) {
        shortcutPath = undefined;
      }
      const item: LauncherItem = {
        id: itemId,
        kind: "launcher",
        name: draft.name.trim(),
        path,
        args,
        targetType,
        categoryId:
          parent?.categoryId ?? draft.categoryId ?? selectedCategoryId(),
        parentId,
        iconPath,
        shortcutPath,
        autoStart: existing?.autoStart ?? false,
        schedule: existing?.schedule,
        searchKey: buildSearchKey(draft.name, `${path} ${args}`),
        order: existing?.order ?? data.items.length,
        launchCount: existing?.launchCount ?? 0,
        createdAt: existing?.createdAt ?? now,
        updatedAt: now,
      };
      await persist((current) => ({
        ...current,
        items: current.items.some((value) => value.id === item.id)
          ? current.items.map((value) => (value.id === item.id ? item : value))
          : [...current.items, item],
      }));
      setDraft(null);
      setStatus(
        parent ? "已放入文件夹，图标将在后台补齐" : "已添加，图标将在后台补齐",
      );
      if (!item.iconPath && item.targetType !== "url")
        void fillExtractedIcon(item.path, item.id);
    } finally {
      mutationInFlight.current = false;
    }
  }

  function openNewMemo() {
    memoReadRequest.current += 1;
    const parentId = currentFolder?.id ?? null;
    setMemoDraft({
      name: "",
      content: "",
      categoryId:
        currentFolder?.categoryId ??
        data.settings.defaultMemoCategoryId ??
        selectedCategoryId(),
      parentId,
      lockCategory: false,
    });
  }

  const openMemo = useCallback(async (item: LauncherItem) => {
    const request = ++memoReadRequest.current;
    try {
      setStatus("正在读取备忘录...");
      const content = await readMemo(item.path);
      if (
        request !== memoReadRequest.current ||
        !dataRef.current.items.some((node) => node.id === item.id)
      )
        return;
      setMemoDraft({
        id: item.id,
        name: item.name,
        content,
        path: item.path,
        categoryId: item.categoryId,
        parentId: item.parentId ?? null,
        lockCategory: false,
        createdAt: item.createdAt,
      });
      setStatus("备忘录已打开");
    } catch (error) {
      if (request === memoReadRequest.current)
        setStatus(`读取备忘录失败：${String(error)}`);
    }
  }, []);

  async function submitMemoDraft() {
    if (mutationInFlight.current) return;
    mutationInFlight.current = true;
    try {
      if (!memoDraft) return;
      const memoName =
        memoDraft.name.trim() || (!memoDraft.id ? localMemoTitle() : "");
      if (!memoName) {
        setStatus("备忘录标题不能为空");
        return;
      }
      try {
        const parent = memoDraft.parentId
          ? data.items.find(
              (item) =>
                item.id === memoDraft.parentId &&
                item.kind === "workspaceFolder",
            )
          : undefined;
        const result = await saveMemo(
          memoDraft.path ?? null,
          parent?.path ?? null,
          memoName,
          memoDraft.content,
        );
        const now = new Date().toISOString();
        const existing = memoDraft.id
          ? data.items.find((item) => item.id === memoDraft.id)
          : undefined;
        const item: LauncherItem = {
          id: memoDraft.id ?? newId("memo"),
          kind: "memo",
          name: memoName,
          path: result.path,
          categoryId: memoDraft.categoryId,
          parentId: memoDraft.parentId,
          searchKey: buildSearchKey(memoName, memoDraft.content),
          order: existing?.order ?? data.items.length,
          createdAt: existing?.createdAt ?? now,
          updatedAt: now,
        };
        await persist((current) => ({
          ...current,
          items: current.items.some((node) => node.id === item.id)
            ? current.items.map((node) => (node.id === item.id ? item : node))
            : [...current.items, item],
        }));
        setMemoDraft(null);
        setStatus("备忘录已保存");
      } catch (error) {
        setStatus(`保存备忘录失败：${String(error)}`);
      }
    } finally {
      mutationInFlight.current = false;
    }
  }

  function openNewFolder() {
    const parentId = currentFolder?.id ?? null;
    setFolderDraft({
      name: "",
      categoryId: currentFolder?.categoryId ?? selectedCategoryId(),
      parentId,
      lockCategory: Boolean(parentId),
    });
  }

  const openFolderEditor = useCallback((item: LauncherItem) => {
    setFolderDraft({
      id: item.id,
      name: item.name,
      path: item.path,
      categoryId: item.categoryId,
      parentId: item.parentId ?? null,
      lockCategory: true,
      createdAt: item.createdAt,
    });
  }, []);

  async function submitFolderDraft() {
    if (mutationInFlight.current) return;
    mutationInFlight.current = true;
    try {
      if (!folderDraft?.name.trim()) {
        setStatus("文件夹名称不能为空");
        return;
      }
      try {
        const parent = folderDraft.parentId
          ? data.items.find(
              (item) =>
                item.id === folderDraft.parentId &&
                item.kind === "workspaceFolder",
            )
          : undefined;
        const result = folderDraft.path
          ? await renameWorkspaceFolder(folderDraft.path, folderDraft.name)
          : await createWorkspaceFolder(parent?.path ?? null, folderDraft.name);
        const now = new Date().toISOString();
        const existing = folderDraft.id
          ? data.items.find((item) => item.id === folderDraft.id)
          : undefined;
        const item: LauncherItem = {
          id: folderDraft.id ?? newId("folder"),
          kind: "workspaceFolder",
          name: folderDraft.name.trim(),
          path: result.path,
          categoryId: folderDraft.categoryId,
          parentId: folderDraft.parentId,
          searchKey: buildSearchKey(folderDraft.name, ""),
          order: existing?.order ?? data.items.length,
          createdAt: existing?.createdAt ?? now,
          updatedAt: now,
        };
        await persist((current) => ({
          ...current,
          items: current.items.some((node) => node.id === item.id)
            ? current.items.map((node) => {
                if (node.id === item.id) return item;
                if (folderDraft.path && node.id !== item.id) {
                  return {
                    ...node,
                    path: replacePathPrefix(
                      node.path,
                      folderDraft.path,
                      result.path,
                    ),
                    shortcutPath: node.shortcutPath
                      ? replacePathPrefix(
                          node.shortcutPath,
                          folderDraft.path,
                          result.path,
                        )
                      : undefined,
                  };
                }
                return node;
              })
            : [...current.items, item],
        }));
        setFolderDraft(null);
        setStatus(folderDraft.path ? "文件夹已重命名" : "文件夹已创建");
      } catch (error) {
        setStatus(`保存文件夹失败：${String(error)}`);
      }
    } finally {
      mutationInFlight.current = false;
    }
  }

  function requestRemoveNode(item: LauncherItem) {
    const title =
      item.kind === "workspaceFolder"
        ? "删除文件夹"
        : item.kind === "memo"
          ? "删除备忘录"
          : "删除启动项";
    const description =
      item.kind === "workspaceFolder"
        ? `将删除「${item.name}」及其所有内容。受管理的文件会移入回收站。`
        : `将删除「${item.name}」。受管理的文件会移入回收站。`;
    setDeleteConfirmation({
      kind: "node",
      targetId: item.id,
      title,
      description,
    });
  }

  async function removeNode(item: LauncherItem) {
    if (mutationInFlight.current) return;
    mutationInFlight.current = true;
    try {
      try {
        const removedIds =
          item.kind === "workspaceFolder"
            ? collectDescendantIds(data.items, item.id)
            : new Set([item.id]);
        const managedPaths = [
          ...new Set(
            data.items
              .filter((node) => removedIds.has(node.id))
              .flatMap((node) => [node.path, node.shortcutPath])
              .filter((path): path is string => Boolean(path)),
          ),
        ];
        await persist((current) => ({
          ...current,
          items: current.items.filter((node) => !removedIds.has(node.id)),
        }));
        for (const path of managedPaths) await recycleWorkspacePath(path);
        if (currentFolderId && removedIds.has(currentFolderId))
          setCurrentFolderId(null);
        setDraft(null);
        setMemoDraft(null);
        setFolderDraft(null);
        if (scheduleDraft && removedIds.has(scheduleDraft.itemId))
          setScheduleDraft(null);
        setStatus("已删除");
      } catch (error) {
        setStatus(`删除失败：${String(error)}`);
      }
    } finally {
      mutationInFlight.current = false;
    }
  }

  async function confirmDelete() {
    const confirmation = deleteConfirmation;
    if (!confirmation) return;
    setDeleteConfirmation(null);
    if (confirmation.kind === "category") {
      deleteCategory(confirmation.targetId);
      return;
    }
    const item = data.items.find((node) => node.id === confirmation.targetId);
    if (item) await removeNode(item);
  }

  const runItem = useCallback(
    async (item: LauncherItem, source: "manual" | "scheduled" = "manual") => {
      if (!isLauncher(item)) return;
      try {
        await launchTarget(
          item.path,
          item.args,
          item.targetType,
          item.shortcutPath,
        );
        persist((current) => ({
          ...current,
          items: current.items.map((value) =>
            value.id === item.id
              ? {
                  ...value,
                  launchCount: (value.launchCount ?? 0) + 1,
                  updatedAt: new Date().toISOString(),
                }
              : value,
          ),
        }));
        if (source === "manual") {
          setQuery("");
          if (data.settings.autoHideAfterLaunch) await hideMainWindow("launch");
        }
        setStatus(
          source === "scheduled"
            ? `已定时启动 ${item.name}`
            : `已启动 ${item.name}`,
        );
      } catch (error) {
        setStatus(`启动失败：${String(error)}`);
      }
    },
    [persist, data.settings.autoHideAfterLaunch],
  );

  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    let disposed = false;
    const subscriptions: (() => void)[] = [];
    const keep = (unlisten: () => void) => {
      if (disposed) unlisten();
      else subscriptions.push(unlisten);
    };
    void listen<LauncherItem>("item-launched", ({ payload }) => {
      setData((current) => ({
        ...current,
        items: current.items.map((item) =>
          item.id === payload.id
            ? {
                ...item,
                launchCount: Math.max(
                  item.launchCount ?? 0,
                  payload.launchCount ?? 0,
                ),
              }
            : item,
        ),
      }));
    })
      .then(keep)
      .catch((error) => setStatus(String(error)));
    void listen<string>("scheduler-error", ({ payload }) => setStatus(payload))
      .then(keep)
      .catch((error) => setStatus(String(error)));
    return () => {
      disposed = true;
      subscriptions.forEach((unlisten) => unlisten());
    };
  }, []);

  // Scheduling runs in Rust, independently of WebView visibility.
  const { suppressAutoHide } = useWindowBehavior({
    autoHideOnBlur: data.settings.autoHideOnBlur,
    modalOpen,
    lastSavedWindowSize,
    setData,
    setStatus,
  });

  const openCardContextMenu = useCallback(
    (item: LauncherItem, x: number, y: number) => {
      const width = 218;
      const height = isLauncher(item)
        ? item.targetType === "url"
          ? 150
          : 270
        : 100;
      setCardContextMenu({
        item,
        x: Math.max(8, Math.min(x, window.innerWidth - width - 8)),
        y: Math.max(8, Math.min(y, window.innerHeight - height - 8)),
      });
    },
    [],
  );

  async function openProgramDirectory(
    item: LauncherItem,
    destination: "explorer" | "terminal",
  ) {
    try {
      if (destination === "explorer")
        await openProgramInExplorer(item.path, item.shortcutPath);
      else await openProgramInTerminal(item.path);
      setStatus(
        destination === "explorer"
          ? `已在资源管理器中打开「${item.name}」所在目录`
          : `已在终端中打开「${item.name}」所在目录`,
      );
    } catch (error) {
      setStatus(
        `${destination === "explorer" ? "打开资源管理器" : "打开终端"}失败：${String(error)}`,
      );
    }
  }

  function openSchedule(item: LauncherItem) {
    if (!isLauncher(item) || item.targetType === "url") return;
    setScheduleDraft({
      itemId: item.id,
      ...normalizeLaunchSchedule(item.schedule),
    });
  }

  const editNode = useCallback(
    (item: LauncherItem) => {
      if (item.kind === "workspaceFolder") openFolderEditor(item);
      else if (item.kind === "memo") void openMemo(item);
      else if (isLauncher(item)) {
        setDraft({
          id: item.id,
          name: item.name,
          path: item.path,
          args: item.args,
          targetType: item.targetType,
          categoryId: item.categoryId,
          parentId: item.parentId ?? null,
          iconPath: item.iconPath,
          shortcutPath: item.shortcutPath,
        });
        if (item.targetType === "shortcut" && isShortcutPath(item.path)) {
          void resolveTarget(item.path)
            .then((resolved) =>
              setDraft((current) =>
                current?.id === item.id && current.args === (item.args ?? "")
                  ? { ...current, args: resolved.args }
                  : current,
              ),
            )
            .catch((error) => setStatus(String(error)));
        }
      }
    },
    [openFolderEditor, openMemo],
  );

  async function saveSchedule(autoStart: boolean) {
    if (mutationInFlight.current) return;
    mutationInFlight.current = true;
    try {
      if (!scheduleDraft) return;
      const schedule = normalizeLaunchSchedule(scheduleDraft);
      const scheduledItem = data.items.find(
        (item) => item.id === scheduleDraft.itemId,
      );
      if (!scheduledItem) return;
      await persist((current) => ({
        ...current,
        items: current.items.map((item) =>
          item.id === scheduleDraft.itemId
            ? {
                ...item,
                schedule,
                autoStart,
                updatedAt: new Date().toISOString(),
              }
            : item,
        ),
      }));
      setScheduleDraft(null);
      setStatus(schedule.enabled ? "定时启动已保存" : "定时启动已关闭");
    } finally {
      mutationInFlight.current = false;
    }
  }

  async function saveSettings(
    hotkey: string,
    closeToTray: boolean,
    autoStart: boolean,
    startMinimizedToTray: boolean,
    idlePowerSavingEnabled: boolean,
    idlePowerSavingMinutes: number,
    autoHideAfterLaunch: boolean,
    autoHideOnBlur: boolean,
    autoSortByLaunchCount: boolean,
    showCardMeta: boolean,
    launchMode: LaunchMode,
    language: Language,
  ) {
    if (mutationInFlight.current) return;
    mutationInFlight.current = true;
    try {
      try {
        const nextHotkey = hotkey.trim() || DEFAULT_HOTKEY;
        const next: LauncherData = ((current: LauncherData) => ({
          ...current,
          settings: {
            ...current.settings,
            hotkey: nextHotkey,
            closeToTray,
            autoStart,
            startMinimizedToTray,
            idlePowerSavingEnabled,
            idlePowerSavingMinutes: Math.min(
              1440,
              Math.max(1, Math.floor(idlePowerSavingMinutes)),
            ),
            autoHideAfterLaunch,
            autoHideOnBlur,
            autoSortByLaunchCount,
            showCardMeta,
            launchMode,
            language,
          },
        }))(data);
        await persistence.commit(next);
        setData(next);
        setSettingsOpen(false);
        setLanguagePreview(null);
        setStatus("设置已更新");
      } catch (error) {
        setStatus(`设置保存失败：${String(error)}`);
      }
    } finally {
      mutationInFlight.current = false;
    }
  }

  return (
    <Localized language={languagePreview ?? data.settings.language ?? "en"}>
      <main
        className={`shell theme-${data.settings.theme} ${dragActive ? "dragging" : ""}`}
        onDragOver={(event) => event.preventDefault()}
        onDrop={(event) => event.preventDefault()}
      >
        <WindowTitlebar
          powerSaving={powerSaving}
          powerPlanOnly={powerPlanOnly}
          powerRefreshStatus={powerRefreshStatus}
          powerUnavailable={powerUnavailable}
          powerSavingBusy={powerSavingBusy}
          onTogglePowerSaving={() => void togglePowerSaving()}
          theme={data.settings.theme}
          onToggleTheme={toggleTheme}
          onTitlebarInteraction={suppressAutoHide}
        />

        <fieldset className="application-body" disabled={!loaded || !writable}>
          <div className="main-layout">
            <aside className="sidebar">
              <SidebarCategoryList
                allCount={data.items.length}
                allSelected={selectedCategory === "all"}
                categories={categories}
                categoryCounts={categoryCounts}
                onAddCategory={addCategory}
                onDeleteCategory={requestDeleteCategory}
                onOpenSettings={() => {
                  setLanguagePreview(data.settings.language ?? "en");
                  setSettingsOpen(true);
                }}
                onRenameCategory={renameCategory}
                onReorderCategory={reorderCategories}
                onSelectAll={() => selectCategory("all")}
                onSelectCategory={selectCategory}
                selectedCategoryId={selectedCategory}
              />
            </aside>

            <section className="content">
              <header className="topbar">
                <div className="topbar-left">
                  {currentFolder ? (
                    <div className="breadcrumb" aria-label={t("文件夹路径")}>
                      <button
                        onClick={() => setCurrentFolderId(null)}
                        title={t("返回根目录")}
                        type="button"
                      >
                        <Grid2X2 size={14} />
                      </button>
                      {breadcrumbs.map((folder) => (
                        <span key={folder.id}>
                          <ChevronRight size={14} />
                          <button
                            onClick={() => setCurrentFolderId(folder.id)}
                            type="button"
                          >
                            {folder.name}
                          </button>
                        </span>
                      ))}
                    </div>
                  ) : null}
                </div>
                <div className="actions">
                  <label className="search">
                    <Search size={18} />
                    <input
                      autoFocus
                      ref={searchInputRef}
                      onChange={(event) => setQuery(event.target.value)}
                      placeholder={t("搜索名称、备忘录或拼音首字母")}
                      value={query}
                    />
                  </label>
                  <button
                    aria-expanded={createMenu?.launcherMode === "launcher"}
                    aria-haspopup="menu"
                    aria-label={t("新建内容")}
                    className="primary icon-primary"
                    onClick={openToolbarCreateMenu}
                    title={t("新建内容")}
                    type="button"
                  >
                    <Plus size={18} />
                  </button>
                </div>
              </header>

              <DndContext
                sensors={sensors}
                collisionDetection={closestCenter}
                onDragEnd={handleItemDragEnd}
              >
                <SortableContext
                  items={visibleItems.map((item) => item.id)}
                  strategy={rectSortingStrategy}
                >
                  <section
                    aria-label={t("启动项列表")}
                    className={`grid ${query.trim() || data.settings.autoSortByLaunchCount ? "sorting-disabled" : ""}`}
                    onContextMenu={(event) => {
                      const target = event.target;
                      if (
                        target instanceof Element &&
                        target.closest(
                          ".app-card, button, input, textarea, select",
                        )
                      )
                        return;
                      event.preventDefault();
                      openCreateMenu(event.clientX, event.clientY, "shortcut");
                    }}
                  >
                    {visibleItems.map((item) => (
                      <SortableAppCard
                        categoryName={
                          item.categoryId === "all"
                            ? "全部"
                            : (categoryIndex.get(item.categoryId)?.name ??
                              "未分组")
                        }
                        iconBasePath={dataPath}
                        item={item}
                        key={item.id}
                        launchMode={data.settings.launchMode}
                        showCardMeta={data.settings.showCardMeta}
                        onEdit={editNode}
                        onOpenFolder={enterFolder}
                        onOpenMemo={openMemo}
                        onOpenContextMenu={openCardContextMenu}
                        onRun={runItem}
                      />
                    ))}
                    {!visibleItems.length ? (
                      <div className="empty">
                        <img
                          alt=""
                          className="empty-icon"
                          src="/app-icon.png"
                        />
                        <h2>
                          {query ? t("没有找到匹配项") : t("这里还没有内容")}
                        </h2>
                        <p>
                          {query
                            ? t(
                                "试试标题、备忘录正文、英文缩写或中文拼音首字母。",
                              )
                            : t("添加快捷方式，或新建备忘录。")}
                        </p>
                        <div className="empty-actions">
                          <button
                            className="ghost"
                            onClick={openShortcutDraft}
                            type="button"
                          >
                            <Link2 size={18} />
                            {t("添加快捷方式")}
                          </button>
                          <button
                            className="primary"
                            onClick={openNewMemo}
                            type="button"
                          >
                            <StickyNote size={18} />
                            {t("新建备忘录")}
                          </button>
                        </div>
                        {!query ? (
                          <span className="empty-drop-hint">
                            <MousePointer2 size={15} />
                            {t("可直接拖入快捷方式")}
                          </span>
                        ) : null}
                      </div>
                    ) : null}
                  </section>
                </SortableContext>
              </DndContext>

              <footer className="status">
                <span>{t(saving ? "保存中..." : status)}</span>
                <button onClick={revealDataDir} type="button">
                  {dataPath || "数据目录"}
                </button>
              </footer>
            </section>
          </div>
        </fieldset>
        {(!loaded || !writable) && (
          <div className="load-error" role="alert">
            <strong>
              {t(
                loadError
                  ? "数据读取失败，原文件已保留"
                  : !loaded
                    ? "正在读取启动器数据..."
                    : "数据目录不可写",
              )}
            </strong>
            <p>{loadError ?? status}</p>
            <button type="button" onClick={() => window.location.reload()}>
              {t("重试")}
            </button>
          </div>
        )}
        {draft ? (
          <ItemModal
            categories={categories}
            draft={draft}
            folders={data.items.filter(
              (item) => item.kind === "workspaceFolder",
            )}
            onChange={setDraft}
            onClose={() => setDraft(null)}
            onDelete={
              draft.id
                ? () => {
                    const item = data.items.find(
                      (node) => node.id === draft.id,
                    );
                    if (item) requestRemoveNode(item);
                  }
                : undefined
            }
            onPickIcon={pickIcon}
            onPickTarget={pickTarget}
            onSubmit={() => void submitDraft()}
          />
        ) : null}

        {memoDraft ? (
          <MemoModal
            categories={categories}
            draft={memoDraft}
            folders={data.items.filter(
              (item) => item.kind === "workspaceFolder",
            )}
            onChange={setMemoDraft}
            onClose={() => {
              memoReadRequest.current += 1;
              setMemoDraft(null);
            }}
            onDelete={
              memoDraft.id
                ? () => {
                    const item = data.items.find(
                      (node) => node.id === memoDraft.id,
                    );
                    if (item) requestRemoveNode(item);
                  }
                : undefined
            }
            onSubmit={() => void submitMemoDraft()}
          />
        ) : null}

        {folderDraft ? (
          <FolderModal
            categories={categories}
            draft={folderDraft}
            onChange={setFolderDraft}
            onClose={() => setFolderDraft(null)}
            onDelete={
              folderDraft.id
                ? () => {
                    const item = data.items.find(
                      (node) => node.id === folderDraft.id,
                    );
                    if (item) requestRemoveNode(item);
                  }
                : undefined
            }
            onSubmit={() => void submitFolderDraft()}
          />
        ) : null}

        {settingsOpen ? (
          <SettingsModal
            autoStart={data.settings.autoStart}
            startMinimizedToTray={data.settings.startMinimizedToTray}
            idlePowerSavingEnabled={data.settings.idlePowerSavingEnabled}
            idlePowerSavingMinutes={data.settings.idlePowerSavingMinutes}
            autoHideAfterLaunch={data.settings.autoHideAfterLaunch}
            autoHideOnBlur={data.settings.autoHideOnBlur}
            autoSortByLaunchCount={data.settings.autoSortByLaunchCount}
            closeToTray={data.settings.closeToTray}
            hotkey={data.settings.hotkey}
            launchMode={data.settings.launchMode}
            showCardMeta={data.settings.showCardMeta}
            language={languagePreview ?? data.settings.language ?? "en"}
            onLanguageChange={setLanguagePreview}
            onClose={() => {
              setLanguagePreview(null);
              setSettingsOpen(false);
            }}
            onSubmit={saveSettings}
          />
        ) : null}

        {cardContextMenu ? (
          <CardContextMenu
            item={cardContextMenu.item}
            onClose={() => setCardContextMenu(null)}
            onDelete={() => requestRemoveNode(cardContextMenu.item)}
            onEdit={() => editNode(cardContextMenu.item)}
            onOpenExplorer={() =>
              void openProgramDirectory(cardContextMenu.item, "explorer")
            }
            onOpenTerminal={() =>
              void openProgramDirectory(cardContextMenu.item, "terminal")
            }
            onRun={() => void runItem(cardContextMenu.item)}
            onSchedule={() => openSchedule(cardContextMenu.item)}
            x={cardContextMenu.x}
            y={cardContextMenu.y}
          />
        ) : null}

        {createMenu ? (
          <CreateMenu
            launcherMode={createMenu.launcherMode}
            onClose={() => setCreateMenu(null)}
            onNewFolder={openNewFolder}
            onNewLauncher={
              createMenu.launcherMode === "shortcut"
                ? openShortcutDraft
                : () => openLaunchDraft()
            }
            onNewMemo={openNewMemo}
            x={createMenu.x}
            y={createMenu.y}
          />
        ) : null}

        {scheduleDraft ? (
          <ScheduleModal
            autoStart={Boolean(
              data.items.find((item) => item.id === scheduleDraft.itemId)
                ?.autoStart,
            )}
            draft={scheduleDraft}
            onChange={setScheduleDraft}
            onClose={() => setScheduleDraft(null)}
            onSubmit={(autoStart) => void saveSchedule(autoStart)}
          />
        ) : null}

        {deleteConfirmation ? (
          <DeleteConfirmModal
            confirmation={deleteConfirmation}
            onCancel={() => setDeleteConfirmation(null)}
            onConfirm={() => void confirmDelete()}
          />
        ) : null}

        {dragActive ? (
          <div className="drop-overlay">
            <img alt="" className="drop-icon" src="/app-icon.png" />
            <h2>{t("释放以添加启动项")}</h2>
            <p>{t("支持 exe、lnk 快捷方式和文件夹")}</p>
          </div>
        ) : null}
      </main>
    </Localized>
  );
}
