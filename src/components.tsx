import {
  DndContext,
  type DragEndEvent,
  KeyboardSensor,
  PointerSensor,
  closestCenter,
  useDroppable,
  useSensor,
  useSensors,
} from "@dnd-kit/core";
import {
  SortableContext,
  sortableKeyboardCoordinates,
  useSortable,
  verticalListSortingStrategy,
} from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  AppWindow,
  Clock3,
  Download,
  Edit3,
  Eye,
  FilePenLine,
  Folder,
  FolderOpen,
  FolderPlus,
  Grid2X2,
  Keyboard,
  Leaf,
  Link2,
  Maximize2,
  Minus,
  Moon,
  Play,
  Plus,
  RefreshCw,
  Settings,
  StickyNote,
  Sun,
  Terminal,
  Trash2,
  X,
} from "lucide-react";
import {
  type MouseEvent as ReactMouseEvent,
  memo,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { useTranslation } from "./i18n";
import { assetUrl, checkForUpdate, installUpdate } from "./tauri";
import type {
  Category,
  ItemDraft,
  Language,
  LaunchMode,
  LaunchScheduleMode,
  LauncherItem,
  PowerSavingStatus,
  TargetType,
  Theme,
  UpdateInfo,
} from "./types";
import { DEFAULT_DAILY_TIME, WEEKDAYS, isLauncher } from "./utils";
import { folderLabels } from "./workspace";

import {
  APP_VERSION,
  CreateMenuState,
  DEFAULT_HOTKEY,
  DeleteConfirmation,
  FolderDraft,
  INTERVAL_PRESETS,
  MemoDraft,
  ScheduleDraft,
  UPDATE_CHECK_FEEDBACK_MS,
  inferType,
  isShortcutPath,
  itemLabel,
  nextAvailableScheduleTime,
} from "./appModel";
export interface DeleteConfirmModalProps {
  confirmation: DeleteConfirmation;
  onCancel: () => void;
  onConfirm: () => void;
}

export function DeleteConfirmModal({
  confirmation,
  onCancel,
  onConfirm,
}: DeleteConfirmModalProps) {
  const t = useTranslation();
  return (
    <div className="modal-backdrop confirm-backdrop">
      <section
        aria-labelledby="delete-confirm-title"
        aria-modal="true"
        className="modal confirm-modal"
        role="alertdialog"
      >
        <header>
          <h2 id="delete-confirm-title">{t(confirmation.title)}</h2>
          <button
            aria-label={t("关闭确认")}
            onClick={onCancel}
            title={t("取消")}
            type="button"
          >
            <X size={18} />
          </button>
        </header>
        <div className="confirm-body">
          <span aria-hidden="true" className="confirm-icon">
            <Trash2 size={20} />
          </span>
          <p>{t(confirmation.description)}</p>
        </div>
        <footer>
          <button className="ghost" onClick={onCancel} type="button">
            {t("取消")}
          </button>
          <button
            className="danger confirm-delete"
            onClick={onConfirm}
            type="button"
          >
            <Trash2 size={16} />
            {t("删除")}
          </button>
        </footer>
      </section>
    </div>
  );
}

export interface SidebarCategoryListProps {
  allCount: number;
  allSelected: boolean;
  categories: Category[];
  categoryCounts: Map<string, number>;
  onAddCategory: (name: string) => void;
  onDeleteCategory: (id: string) => void;
  onOpenSettings: () => void;
  onRenameCategory: (id: string, name: string) => void;
  onReorderCategory: (activeId: string, overId: string) => void;
  onSelectAll: () => void;
  onSelectCategory: (id: string) => void;
  selectedCategoryId: string;
}

export function SidebarCategoryList({
  allCount,
  allSelected,
  categories,
  categoryCounts,
  onAddCategory,
  onDeleteCategory,
  onOpenSettings,
  onRenameCategory,
  onReorderCategory,
  onSelectAll,
  onSelectCategory,
  selectedCategoryId,
}: SidebarCategoryListProps) {
  const t = useTranslation();
  const [addingCategory, setAddingCategory] = useState(false);
  const [newCategoryName, setNewCategoryName] = useState("");
  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 6 } }),
    useSensor(KeyboardSensor, {
      coordinateGetter: sortableKeyboardCoordinates,
    }),
  );

  function submitCategory() {
    const name = newCategoryName.trim();
    setAddingCategory(false);
    setNewCategoryName("");
    if (name) onAddCategory(name);
  }

  function cancelAddingCategory() {
    setAddingCategory(false);
    setNewCategoryName("");
  }

  function handleCategoryDragEnd(event: DragEndEvent) {
    const activeId = String(event.active.id);
    const overId = event.over ? String(event.over.id) : "";
    if (overId && activeId !== overId) onReorderCategory(activeId, overId);
  }

  return (
    <>
      <div className="sidebar-all-row">
        <button
          className={`category ${allSelected ? "active" : ""}`}
          onClick={onSelectAll}
          type="button"
        >
          <Grid2X2 size={18} />
          <span>{t("全部")}</span>
          <b>{allCount}</b>
        </button>
        <button
          aria-label={t("新建分组")}
          className="sidebar-add-category"
          disabled={addingCategory}
          onClick={() => setAddingCategory(true)}
          title={t("新建分组")}
          type="button"
        >
          <Plus size={18} />
        </button>
      </div>
      <DndContext
        sensors={sensors}
        collisionDetection={closestCenter}
        onDragEnd={handleCategoryDragEnd}
      >
        <SortableContext
          items={categories.map((category) => category.id)}
          strategy={verticalListSortingStrategy}
        >
          <div className="category-list">
            {categories.map((category) => (
              <SortableSidebarCategory
                category={category}
                count={categoryCounts.get(category.id) ?? 0}
                disabledDelete={categories.length <= 1}
                key={category.id}
                onDelete={() => onDeleteCategory(category.id)}
                onRename={(name) => onRenameCategory(category.id, name)}
                onSelect={() => onSelectCategory(category.id)}
                selected={selectedCategoryId === category.id}
              />
            ))}
            {addingCategory ? (
              <div className="sidebar-category-create">
                <input
                  aria-label={t("新分组名称")}
                  autoFocus
                  onBlur={submitCategory}
                  onChange={(event) => setNewCategoryName(event.target.value)}
                  onKeyDown={(event) => {
                    event.stopPropagation();
                    if (event.key === "Enter") {
                      event.preventDefault();
                      event.currentTarget.blur();
                    } else if (event.key === "Escape") {
                      event.preventDefault();
                      cancelAddingCategory();
                    }
                  }}
                  onPointerDown={(event) => event.stopPropagation()}
                  placeholder={t("分组名称")}
                  value={newCategoryName}
                />
              </div>
            ) : null}
          </div>
        </SortableContext>
      </DndContext>
      <div className="sidebar-footer">
        <button
          className="settings-button"
          onClick={onOpenSettings}
          type="button"
        >
          <Settings size={17} />
          {t("设置")}
        </button>
      </div>
    </>
  );
}

export interface SortableSidebarCategoryProps {
  category: Category;
  count: number;
  disabledDelete: boolean;
  onDelete: () => void;
  onRename: (name: string) => void;
  onSelect: () => void;
  selected: boolean;
}

export function SortableSidebarCategory({
  category,
  count,
  disabledDelete,
  onDelete,
  onRename,
  onSelect,
  selected,
}: SortableSidebarCategoryProps) {
  const t = useTranslation();
  const {
    attributes,
    listeners,
    setNodeRef,
    transform,
    transition,
    isDragging,
  } = useSortable({ id: category.id });
  const [editing, setEditing] = useState(false);
  const [name, setName] = useState(category.name);
  const style = { transform: CSS.Transform.toString(transform), transition };

  useEffect(() => {
    if (!editing) setName(category.name);
  }, [category.name, editing]);

  function startEditing() {
    setName(category.name);
    setEditing(true);
  }

  function submitRename() {
    const nextName = name.trim();
    if (nextName && nextName !== category.name) onRename(nextName);
    setEditing(false);
  }

  function cancelRename() {
    setName(category.name);
    setEditing(false);
  }

  return (
    <div
      className={`sidebar-category-row ${selected ? "active" : ""} ${isDragging ? "drag-sorting" : ""}`}
      ref={setNodeRef}
      style={style}
      {...attributes}
      {...listeners}
    >
      {editing ? (
        <div className="sidebar-category-editor">
          <i style={{ background: category.color }} />
          <input
            aria-label={t("分组名称")}
            autoFocus
            onBlur={submitRename}
            onChange={(event) => setName(event.target.value)}
            onKeyDown={(event) => {
              event.stopPropagation();
              if (event.key === "Enter") {
                event.preventDefault();
                event.currentTarget.blur();
              } else if (event.key === "Escape") {
                event.preventDefault();
                cancelRename();
              }
            }}
            onPointerDown={(event) => event.stopPropagation()}
            value={name}
          />
        </div>
      ) : (
        <>
          <button
            className={`category sidebar-category-main ${selected ? "active" : ""}`}
            onClick={onSelect}
            type="button"
          >
            <i style={{ background: category.color }} />
            <span>{category.name}</span>
            <b>{count}</b>
          </button>
          <button
            aria-label={t(`编辑分组 ${category.name}`)}
            className="sidebar-category-edit"
            onClick={(event) => {
              event.stopPropagation();
              startEditing();
            }}
            onPointerDown={(event) => event.stopPropagation()}
            title={t("编辑分组名称")}
            type="button"
          >
            <Edit3 size={15} />
          </button>
          <button
            aria-label={t(`删除分组 ${category.name}`)}
            className="sidebar-category-delete"
            disabled={disabledDelete}
            onClick={(event) => {
              event.stopPropagation();
              onDelete();
            }}
            onPointerDown={(event) => event.stopPropagation()}
            title={t(disabledDelete ? "至少保留一个分组" : "删除分组")}
            type="button"
          >
            <Trash2 size={15} />
          </button>
        </>
      )}
    </div>
  );
}

export interface SortableAppCardProps {
  categoryName: string;
  iconBasePath: string;
  item: LauncherItem;
  launchMode: LaunchMode;
  showCardMeta: boolean;
  onEdit: (item: LauncherItem) => void;
  onOpenFolder: (item: LauncherItem) => void;
  onOpenMemo: (item: LauncherItem) => void;
  onOpenContextMenu: (item: LauncherItem, x: number, y: number) => void;
  onRun: (item: LauncherItem) => void;
}

export const SortableAppCard = memo(function SortableAppCard({
  categoryName,
  iconBasePath,
  item,
  launchMode,
  onEdit,
  onOpenFolder,
  onOpenMemo,
  onOpenContextMenu,
  onRun,
  showCardMeta,
}: SortableAppCardProps) {
  const t = useTranslation();
  const folder = item.kind === "workspaceFolder";
  const sortable = useSortable({ id: item.id, disabled: folder });
  const droppable = useDroppable({
    id: `folder-drop-${item.id}`,
    disabled: !folder,
  });
  const style = {
    transform: CSS.Transform.toString(sortable.transform),
    transition: sortable.transition,
  };
  const isOverFolder = folder && droppable.isOver;
  const isDragging = sortable.isDragging;
  const hasSchedule = isLauncher(item) && Boolean(item.schedule?.enabled);
  const iconSrc = assetUrl(item.iconPath, iconBasePath);
  const [failedIconSrc, setFailedIconSrc] = useState<string>();
  const icon =
    item.kind === "memo" ? (
      <StickyNote size={34} />
    ) : folder ? (
      <FolderOpen size={34} />
    ) : iconSrc && iconSrc !== failedIconSrc ? (
      <img alt="" src={iconSrc} onError={() => setFailedIconSrc(iconSrc)} />
    ) : item.targetType === "folder" ? (
      <FolderOpen size={34} />
    ) : item.targetType === "url" ? (
      <Link2 size={34} />
    ) : (
      <AppWindow size={34} />
    );

  function activate() {
    if (folder) onOpenFolder(item);
    else if (item.kind === "memo") onOpenMemo(item);
    else if (launchMode === "single") onRun(item);
  }

  return (
    <article
      className={`app-card ${folder ? "workspace-folder-card" : ""} ${hasSchedule ? "has-schedule" : ""} ${isDragging ? "drag-sorting" : ""} ${isOverFolder ? "folder-drop-target" : ""}`}
      onDoubleClick={
        isLauncher(item) && launchMode === "double"
          ? () => onRun(item)
          : undefined
      }
      onContextMenu={(event) => {
        event.preventDefault();
        event.stopPropagation();
        onOpenContextMenu(item, event.clientX, event.clientY);
      }}
      ref={folder ? droppable.setNodeRef : sortable.setNodeRef}
      style={style}
      {...(!folder ? sortable.attributes : {})}
      {...(!folder ? sortable.listeners : {})}
    >
      <button className="app-main" onClick={activate} type="button">
        <span className="app-icon">{icon}</span>
        <span className="app-name">{item.name}</span>
        {showCardMeta ? (
          <span className="app-meta">
            {t(itemLabel(item))}
            <i />
            {categoryName}
          </span>
        ) : null}
      </button>
      <div className="card-tools">
        <button
          onPointerDown={(event) => event.stopPropagation()}
          onClick={() => onEdit(item)}
          title={t(
            folder ? "重命名" : item.kind === "memo" ? "编辑备忘录" : "编辑",
          )}
          type="button"
        >
          <Edit3 size={16} />
        </button>
      </div>
      {hasSchedule ? (
        <span
          aria-label={t("已设置定时启动")}
          className="schedule-badge"
          title={t("已设置定时启动")}
        >
          <Clock3 size={12} />
          {t("定时")}
        </span>
      ) : null}
      {isOverFolder ? (
        <span className="folder-drop-hint">{t("放入文件夹")}</span>
      ) : null}
    </article>
  );
});

export interface CardContextMenuProps {
  item: LauncherItem;
  onClose: () => void;
  onDelete: () => void;
  onEdit: () => void;
  onOpenExplorer: () => void;
  onOpenTerminal: () => void;
  onRun: () => void;
  onSchedule: () => void;
  x: number;
  y: number;
}

export function CardContextMenu({
  item,
  onClose,
  onDelete,
  onEdit,
  onOpenExplorer,
  onOpenTerminal,
  onRun,
  onSchedule,
  x,
  y,
}: CardContextMenuProps) {
  const t = useTranslation();
  function invoke(action: () => void) {
    onClose();
    action();
  }

  const launcher = isLauncher(item);
  const canOpenLocation = launcher && item.targetType !== "url";
  const canSchedule = canOpenLocation;

  return (
    <div
      aria-label={t(`${item.name} 操作菜单`)}
      className="card-context-menu"
      onContextMenu={(event) => event.preventDefault()}
      onPointerDown={(event) => event.stopPropagation()}
      role="menu"
      style={{ left: x, top: y }}
    >
      {launcher ? (
        <button onClick={() => invoke(onRun)} role="menuitem" type="button">
          <Play size={16} />
          {t("运行")}
        </button>
      ) : null}
      {canSchedule ? (
        <button
          onClick={() => invoke(onSchedule)}
          role="menuitem"
          type="button"
        >
          <Clock3 size={16} />
          {t("定时启动")}
        </button>
      ) : null}
      {canOpenLocation ? (
        <>
          <span className="context-menu-divider" />
          <button
            onClick={() => invoke(onOpenExplorer)}
            role="menuitem"
            type="button"
          >
            <FolderOpen size={16} />
            {t("用资源管理器打开")}
          </button>
          <button
            onClick={() => invoke(onOpenTerminal)}
            role="menuitem"
            type="button"
          >
            <Terminal size={16} />
            {t("在终端中打开")}
          </button>
        </>
      ) : null}
      <span className="context-menu-divider" />
      <button onClick={() => invoke(onEdit)} role="menuitem" type="button">
        <Edit3 size={16} />
        {t("编辑")}
      </button>
      <button
        className="context-menu-danger"
        onClick={() => invoke(onDelete)}
        role="menuitem"
        type="button"
      >
        <Trash2 size={16} />
        {t("删除")}
      </button>
    </div>
  );
}

export interface CreateMenuProps {
  launcherMode: CreateMenuState["launcherMode"];
  onClose: () => void;
  onNewFolder: () => void;
  onNewLauncher: () => void;
  onNewMemo: () => void;
  x: number;
  y: number;
}

export function CreateMenu({
  launcherMode,
  onClose,
  onNewFolder,
  onNewLauncher,
  onNewMemo,
  x,
  y,
}: CreateMenuProps) {
  const t = useTranslation();
  const launcherLabel =
    launcherMode === "shortcut" ? "添加快捷方式" : "添加启动项";

  function invoke(action: () => void) {
    onClose();
    action();
  }

  return (
    <div
      aria-label={t("新建菜单")}
      className="create-menu"
      onContextMenu={(event) => event.preventDefault()}
      onPointerDown={(event) => event.stopPropagation()}
      role="menu"
      style={{ left: x, top: y }}
    >
      <button onClick={() => invoke(onNewFolder)} role="menuitem" type="button">
        <FolderPlus size={16} />
        {t("新建文件夹")}
      </button>
      <button onClick={() => invoke(onNewMemo)} role="menuitem" type="button">
        <StickyNote size={16} />
        {t("新建备忘录")}
      </button>
      <button
        onClick={() => invoke(onNewLauncher)}
        role="menuitem"
        type="button"
      >
        {launcherMode === "shortcut" ? (
          <Link2 size={16} />
        ) : (
          <AppWindow size={16} />
        )}
        {t(launcherLabel)}
      </button>
    </div>
  );
}

export interface WindowTitlebarProps {
  powerSaving: boolean;
  powerPlanOnly: boolean;
  powerRefreshStatus: PowerSavingStatus | null;
  powerSavingBusy: boolean;
  powerUnavailable: string | null;
  onTogglePowerSaving: () => void;
  theme: Theme;
  onTitlebarInteraction: () => void;
  onToggleTheme: () => void;
}

export function WindowTitlebar({
  theme,
  powerSaving,
  powerPlanOnly,
  powerRefreshStatus,
  powerSavingBusy,
  powerUnavailable,
  onTogglePowerSaving,
  onTitlebarInteraction,
  onToggleTheme,
}: WindowTitlebarProps) {
  const t = useTranslation();
  const powerSavingLabel = powerSavingBusy
    ? "正在切换节能模式..."
    : (powerRefreshStatus?.refreshPendingCount ?? 0) > 0
      ? "点击重试恢复原电源设置和屏幕刷新率"
      : powerSaving
        ? powerPlanOnly
          ? "仅节能电源计划已开启；点击恢复原电源设置"
          : "关闭节能并恢复原电源设置"
        : powerPlanOnly
          ? "系统节能不可用；点击开启节能电源计划"
          : "开启 Windows 节能模式和节能电源计划";
  const powerTitle = [
    powerUnavailable ?? t(powerSavingLabel),
    t("开启节能时尝试将支持的屏幕降至 60 Hz；关闭时恢复原刷新率"),
    powerRefreshStatus && powerRefreshStatus.refreshChangedCount > 0
      ? t(`已将 ${powerRefreshStatus.refreshChangedCount} 块屏幕降至 60 Hz`)
      : "",
    powerRefreshStatus && powerRefreshStatus.refreshPendingCount > 0
      ? t(`${powerRefreshStatus.refreshPendingCount} 块屏幕待恢复`)
      : "",
    powerRefreshStatus?.refreshWarning ? t("部分屏幕未调整或恢复失败") : "",
    powerRefreshStatus?.refreshWarning ?? "",
  ]
    .filter(Boolean)
    .join("\n");
  async function startDrag(event: ReactMouseEvent) {
    if (!("__TAURI_INTERNALS__" in window)) return;
    onTitlebarInteraction();
    const appWindow = getCurrentWindow();
    if (event.detail > 1) {
      await appWindow.toggleMaximize();
      return;
    }
    await appWindow.startDragging();
  }

  async function control(action: "minimize" | "maximize" | "close") {
    if (!("__TAURI_INTERNALS__" in window)) return;
    const appWindow = getCurrentWindow();
    if (action === "minimize") await appWindow.minimize();
    else if (action === "maximize") await appWindow.toggleMaximize();
    else await appWindow.close();
  }

  return (
    <header className="window-titlebar">
      <div
        className="titlebar-drag"
        onMouseDown={(event) => void startDrag(event)}
      >
        <div className="titlebar-brand">
          <div className="brand-mark">
            <img alt="" src="/app-icon.png" />
          </div>
          <div className="brand-copy">
            <strong>Quick Launcher</strong>
            <span>{t("桌面快速启动器")}</span>
          </div>
        </div>
      </div>
      <div className="window-controls">
        <button
          aria-label={t(powerSavingLabel)}
          aria-pressed={powerSaving}
          aria-busy={powerSavingBusy}
          className={`power-saving-toggle${powerSaving ? " active" : ""}`}
          disabled={powerSavingBusy || powerUnavailable !== null}
          onClick={() => {
            onTitlebarInteraction();
            onTogglePowerSaving();
          }}
          title={powerTitle}
          type="button"
        >
          <Leaf size={17} />
        </button>
        <button
          aria-label={t(
            theme === "light" ? "切换为深色模式" : "切换为浅色模式",
          )}
          className="theme-toggle"
          onClick={() => {
            onTitlebarInteraction();
            onToggleTheme();
          }}
          title={t(theme === "light" ? "切换为深色模式" : "切换为浅色模式")}
          type="button"
        >
          {theme === "light" ? <Moon size={16} /> : <Sun size={16} />}
        </button>
        <button
          onClick={() => void control("minimize")}
          title={t("最小化")}
          type="button"
        >
          <Minus size={16} />
        </button>
        <button
          onClick={() => void control("maximize")}
          title={t("最大化/还原")}
          type="button"
        >
          <Maximize2 size={15} />
        </button>
        <button
          className="close-window"
          onClick={() => void control("close")}
          title={t("关闭")}
          type="button"
        >
          <X size={16} />
        </button>
      </div>
    </header>
  );
}

export interface ItemModalProps {
  categories: Category[];
  draft: ItemDraft;
  folders: LauncherItem[];
  onChange: (draft: ItemDraft) => void;
  onClose: () => void;
  onDelete?: () => void;
  onPickIcon: () => void;
  onPickTarget: (type: TargetType) => void;
  onSubmit: () => void;
}

export function ItemModal({
  categories,
  draft,
  folders,
  onChange,
  onClose,
  onDelete,
  onPickIcon,
  onPickTarget,
  onSubmit,
}: ItemModalProps) {
  const t = useTranslation();
  const labels = useMemo(() => folderLabels(folders), [folders]);
  const availableFolders = useMemo(
    () =>
      folders
        .filter((folder) => folder.categoryId === draft.categoryId)
        .sort(
          (a, b) =>
            a.order - b.order || a.name.localeCompare(b.name, "zh-Hans-CN"),
        ),
    [draft.categoryId, folders],
  );
  return (
    <div className="modal-backdrop">
      <section className="modal">
        <header>
          <h2>{draft.id ? t("编辑启动项") : t("添加启动项")}</h2>
          <button onClick={onClose} title={t("关闭")} type="button">
            <X size={18} />
          </button>
        </header>
        <div className="form-grid">
          <label className="wide">
            {t("名称")}
            <input
              value={draft.name}
              onChange={(event) =>
                onChange({ ...draft, name: event.target.value })
              }
            />
          </label>
          <label>
            {t("分组")}
            <select
              value={draft.categoryId}
              onChange={(event) =>
                onChange({
                  ...draft,
                  categoryId: event.target.value,
                  parentId: null,
                })
              }
            >
              {draft.categoryId === "all" ? (
                <option value="all">{t("全部")}</option>
              ) : null}
              {categories.map((category) => (
                <option key={category.id} value={category.id}>
                  {category.name}
                </option>
              ))}
            </select>
          </label>
          <label>
            {t("文件夹")}
            <select
              value={draft.parentId ?? ""}
              onChange={(event) => {
                const parentId = event.target.value || null;
                const folder = folders.find((item) => item.id === parentId);
                onChange({
                  ...draft,
                  parentId,
                  categoryId: folder?.categoryId ?? draft.categoryId,
                });
              }}
            >
              <option value="">{t("分组根目录")}</option>
              {availableFolders.map((folder) => (
                <option key={folder.id} value={folder.id}>
                  {labels.get(folder.id)}
                </option>
              ))}
            </select>
          </label>
          <label>
            {t("类型")}
            <select
              value={draft.targetType}
              onChange={(event) => {
                const targetType = event.target.value as TargetType;
                const targetChanged = targetType !== draft.targetType;
                onChange({
                  ...draft,
                  targetType,
                  sourceShortcutPath: targetChanged
                    ? undefined
                    : draft.sourceShortcutPath,
                  shortcutPath: targetChanged ? undefined : draft.shortcutPath,
                });
              }}
            >
              <option value="program">{t("程序")}</option>
              <option value="shortcut">{t("快捷方式")}</option>
              <option value="folder">{t("系统文件夹")}</option>
              <option value="url">{t("网址")}</option>
            </select>
          </label>
          <label>
            {t("启动参数")}
            <input
              value={draft.args}
              onChange={(event) =>
                onChange({ ...draft, args: event.target.value })
              }
              placeholder={t("可选")}
            />
          </label>
          <label className="wide">
            {t("路径")}
            {draft.targetType === "url" ? (
              <input
                value={draft.path}
                onChange={(event) =>
                  onChange({
                    ...draft,
                    path: event.target.value,
                    targetType: "url",
                    sourceShortcutPath: undefined,
                    shortcutPath: undefined,
                  })
                }
                placeholder={t("https://example.com")}
              />
            ) : (
              <div className="inline-input">
                <input
                  value={draft.path}
                  onChange={(event) => {
                    const path = event.target.value;
                    onChange({
                      ...draft,
                      path,
                      targetType: inferType(path),
                      sourceShortcutPath: isShortcutPath(path)
                        ? path
                        : undefined,
                      shortcutPath: undefined,
                    });
                  }}
                />
                <button
                  onClick={() => onPickTarget(draft.targetType)}
                  type="button"
                >
                  <Folder size={16} />
                  {t("选择")}
                </button>
              </div>
            )}
          </label>
          <label className="wide">
            {t("图标")}
            <div className="inline-input">
              <input
                value={draft.iconPath ?? ""}
                onChange={(event) =>
                  onChange({ ...draft, iconPath: event.target.value })
                }
                placeholder={t("自动提取，或手动选择图片/exe/lnk")}
              />
              <button onClick={onPickIcon} type="button">
                <AppWindow size={16} />
                {t("选择")}
              </button>
            </div>
          </label>
        </div>
        <footer className={onDelete ? "split-footer" : ""}>
          {onDelete ? (
            <button className="danger" onClick={onDelete} type="button">
              <Trash2 size={16} />
              {t("删除")}
            </button>
          ) : null}
          <div className="footer-actions">
            <button className="ghost" onClick={onClose} type="button">
              {t("取消")}
            </button>
            <button className="primary" onClick={onSubmit} type="button">
              {t("保存")}
            </button>
          </div>
        </footer>
      </section>
    </div>
  );
}

export interface MemoModalProps {
  categories: Category[];
  draft: MemoDraft;
  folders: LauncherItem[];
  onChange: (draft: MemoDraft) => void;
  onClose: () => void;
  onDelete?: () => void;
  onSubmit: () => void;
}

export function MemoModal({
  categories,
  draft,
  folders,
  onChange,
  onClose,
  onDelete,
  onSubmit,
}: MemoModalProps) {
  const t = useTranslation();
  const labels = useMemo(() => folderLabels(folders), [folders]);
  const [view, setView] = useState<"edit" | "preview">("edit");
  const availableFolders = useMemo(
    () =>
      folders
        .filter((folder) => folder.categoryId === draft.categoryId)
        .sort(
          (a, b) =>
            a.order - b.order || a.name.localeCompare(b.name, "zh-Hans-CN"),
        ),
    [draft.categoryId, folders],
  );
  return (
    <div className="modal-backdrop">
      <section className="modal memo-modal">
        <header>
          <h2>{draft.id ? t("编辑备忘录") : t("新建备忘录")}</h2>
          <button onClick={onClose} title={t("关闭")} type="button">
            <X size={18} />
          </button>
        </header>
        <div className="memo-body">
          <label className="memo-wide">
            {t("标题")}
            <input
              value={draft.name}
              onChange={(event) =>
                onChange({ ...draft, name: event.target.value })
              }
              autoFocus
            />
          </label>
          <label>
            {t("分组")}
            <select
              value={draft.categoryId}
              onChange={(event) =>
                onChange({
                  ...draft,
                  categoryId: event.target.value,
                  parentId: null,
                  lockCategory: false,
                })
              }
            >
              {draft.categoryId === "all" ? (
                <option value="all">{t("全部")}</option>
              ) : null}
              {categories.map((category) => (
                <option key={category.id} value={category.id}>
                  {category.name}
                </option>
              ))}
            </select>
          </label>
          <label>
            {t("文件夹")}
            <select
              value={draft.parentId ?? ""}
              onChange={(event) => {
                const parentId = event.target.value || null;
                const folder = folders.find((item) => item.id === parentId);
                onChange({
                  ...draft,
                  parentId,
                  categoryId: folder?.categoryId ?? draft.categoryId,
                  lockCategory: false,
                });
              }}
            >
              <option value="">{t("分组根目录")}</option>
              {availableFolders.map((folder) => (
                <option key={folder.id} value={folder.id}>
                  {labels.get(folder.id) ?? folder.name}
                </option>
              ))}
            </select>
          </label>
          <div className="segmented memo-tabs">
            <button
              className={view === "edit" ? "active" : ""}
              onClick={() => setView("edit")}
              type="button"
            >
              <FilePenLine size={16} />
              {t("编辑")}
            </button>
            <button
              className={view === "preview" ? "active" : ""}
              onClick={() => setView("preview")}
              type="button"
            >
              <Eye size={16} />
              {t("预览")}
            </button>
          </div>
          {view === "edit" ? (
            <textarea
              aria-label={t("备忘录 Markdown 内容")}
              value={draft.content}
              onChange={(event) =>
                onChange({ ...draft, content: event.target.value })
              }
              placeholder={t("使用 Markdown 记录内容")}
            />
          ) : (
            <div className="markdown-preview">
              <ReactMarkdown remarkPlugins={[remarkGfm]}>
                {draft.content || "*空白备忘录*"}
              </ReactMarkdown>
            </div>
          )}
        </div>
        <footer className={onDelete ? "split-footer" : ""}>
          {onDelete ? (
            <button className="danger" onClick={onDelete} type="button">
              <Trash2 size={16} />
              {t("删除")}
            </button>
          ) : null}
          <div className="footer-actions">
            <button className="ghost" onClick={onClose} type="button">
              {t("取消")}
            </button>
            <button className="primary" onClick={onSubmit} type="button">
              {t("保存")}
            </button>
          </div>
        </footer>
      </section>
    </div>
  );
}

export interface FolderModalProps {
  categories: Category[];
  draft: FolderDraft;
  onChange: (draft: FolderDraft) => void;
  onClose: () => void;
  onDelete?: () => void;
  onSubmit: () => void;
}

export function FolderModal({
  categories,
  draft,
  onChange,
  onClose,
  onDelete,
  onSubmit,
}: FolderModalProps) {
  const t = useTranslation();
  return (
    <div className="modal-backdrop">
      <section className="modal folder-modal">
        <header>
          <h2>{draft.id ? t("重命名文件夹") : t("新建文件夹")}</h2>
          <button onClick={onClose} title={t("关闭")} type="button">
            <X size={18} />
          </button>
        </header>
        <div className="form-grid">
          <label className="wide">
            {t("名称")}
            <input
              autoFocus
              value={draft.name}
              onChange={(event) =>
                onChange({ ...draft, name: event.target.value })
              }
            />
          </label>
          <label className="wide">
            {t("分组")}
            <select
              disabled={draft.lockCategory}
              value={draft.categoryId}
              onChange={(event) =>
                onChange({ ...draft, categoryId: event.target.value })
              }
            >
              {draft.categoryId === "all" ? (
                <option value="all">{t("全部")}</option>
              ) : null}
              {categories.map((category) => (
                <option key={category.id} value={category.id}>
                  {category.name}
                </option>
              ))}
            </select>
          </label>
        </div>
        <footer className={onDelete ? "split-footer" : ""}>
          {onDelete ? (
            <button className="danger" onClick={onDelete} type="button">
              <Trash2 size={16} />
              {t("删除")}
            </button>
          ) : null}
          <div className="footer-actions">
            <button className="ghost" onClick={onClose} type="button">
              {t("取消")}
            </button>
            <button className="primary" onClick={onSubmit} type="button">
              {t("保存")}
            </button>
          </div>
        </footer>
      </section>
    </div>
  );
}

export interface ScheduleModalProps {
  autoStart: boolean;
  draft: ScheduleDraft;
  onChange: (draft: ScheduleDraft) => void;
  onClose: () => void;
  onSubmit: (autoStart: boolean) => void;
}

export function ScheduleModal({
  autoStart,
  draft,
  onChange,
  onClose,
  onSubmit,
}: ScheduleModalProps) {
  const t = useTranslation();
  const dailyTimes = [...draft.dailyTimes].sort();
  const disabled = !draft.enabled;
  const [nextAutoStart, setNextAutoStart] = useState(autoStart);

  function setMode(mode: LaunchScheduleMode) {
    onChange({
      ...draft,
      mode,
      dailyTimes: draft.dailyTimes.length
        ? draft.dailyTimes
        : [DEFAULT_DAILY_TIME],
    });
  }

  function changeDailyTime(current: string, value: string) {
    onChange({
      ...draft,
      dailyTimes: draft.dailyTimes.map((time) =>
        time === current ? value : time,
      ),
    });
  }

  function removeDailyTime(value: string) {
    if (draft.dailyTimes.length <= 1) return;
    onChange({
      ...draft,
      dailyTimes: draft.dailyTimes.filter((time) => time !== value),
    });
  }

  function toggleWeekday(day: number) {
    const selected = draft.weekdays.includes(day);
    if (selected && draft.weekdays.length <= 1) return;
    const weekdays = selected
      ? draft.weekdays.filter((value) => value !== day)
      : [...draft.weekdays, day].sort((left, right) => left - right);
    onChange({ ...draft, weekdays });
  }

  return (
    <div className="modal-backdrop">
      <section aria-modal="true" className="modal schedule-modal" role="dialog">
        <header>
          <h2>{t("定时启动")}</h2>
          <button onClick={onClose} title={t("关闭")} type="button">
            <X size={18} />
          </button>
        </header>
        <div className="schedule-body">
          <label className="check-row">
            <input
              checked={nextAutoStart}
              onChange={(event) => setNextAutoStart(event.target.checked)}
              type="checkbox"
            />
            {t("开机自动启动")}
          </label>
          <label className="check-row">
            <input
              checked={draft.enabled}
              onChange={(event) =>
                onChange({ ...draft, enabled: event.target.checked })
              }
              type="checkbox"
            />
            {t("启用定时启动")}
          </label>
          <div className={`schedule-fields ${disabled ? "disabled" : ""}`}>
            <div className="schedule-field">
              <span>{t("启动方式")}</span>
              <div className="segmented">
                <button
                  className={draft.mode === "interval" ? "active" : ""}
                  disabled={disabled}
                  onClick={() => setMode("interval")}
                  type="button"
                >
                  {t("按间隔启动")}
                </button>
                <button
                  className={draft.mode === "daily" ? "active" : ""}
                  disabled={disabled}
                  onClick={() => setMode("daily")}
                  type="button"
                >
                  {t("每天定时启动")}
                </button>
              </div>
            </div>

            {draft.mode === "interval" ? (
              <>
                <div className="schedule-field">
                  <span>{t("常用间隔")}</span>
                  <div className="interval-presets">
                    {INTERVAL_PRESETS.map((minutes) => (
                      <button
                        aria-pressed={draft.intervalMinutes === minutes}
                        className={
                          draft.intervalMinutes === minutes ? "active" : ""
                        }
                        disabled={disabled}
                        key={minutes}
                        onClick={() =>
                          onChange({ ...draft, intervalMinutes: minutes })
                        }
                        type="button"
                      >
                        {minutes}
                        {t("分钟")}
                      </button>
                    ))}
                  </div>
                </div>
                <label className="schedule-field">
                  <span>{t("自定义间隔")}</span>
                  <span className="schedule-minutes-input">
                    <input
                      disabled={disabled}
                      max={10080}
                      min={1}
                      onChange={(event) =>
                        onChange({
                          ...draft,
                          intervalMinutes: Number(event.target.value),
                        })
                      }
                      type="number"
                      value={draft.intervalMinutes}
                    />
                    {t("分钟")}
                  </span>
                </label>
              </>
            ) : (
              <>
                <div className="schedule-field weekly-days-field">
                  <span>{t("每周日期")}</span>
                  <div className="weekday-picker">
                    {WEEKDAYS.map((day) => {
                      const selected = draft.weekdays.includes(day.value);
                      return (
                        <button
                          aria-pressed={selected}
                          className={selected ? "active" : ""}
                          disabled={
                            disabled || (selected && draft.weekdays.length <= 1)
                          }
                          key={day.value}
                          onClick={() => toggleWeekday(day.value)}
                          type="button"
                        >
                          {day.label}
                        </button>
                      );
                    })}
                  </div>
                </div>
                <div className="schedule-field daily-times-field">
                  <span>{t("每天时间")}</span>
                  <div className="schedule-time-list">
                    {dailyTimes.map((time, index) => (
                      <div
                        className="schedule-time-row"
                        key={`${time}-${index}`}
                      >
                        <input
                          aria-label={t(`启动时间 ${time}`)}
                          disabled={disabled}
                          onChange={(event) =>
                            changeDailyTime(time, event.target.value)
                          }
                          type="time"
                          value={time}
                        />
                        <button
                          aria-label={t(`移除 ${time}`)}
                          disabled={disabled || dailyTimes.length <= 1}
                          onClick={() => removeDailyTime(time)}
                          title={t("移除时间")}
                          type="button"
                        >
                          <X size={16} />
                        </button>
                      </div>
                    ))}
                    <button
                      aria-label={t("添加启动时间")}
                      className="schedule-add-time"
                      disabled={disabled || dailyTimes.length >= 24}
                      onClick={() =>
                        onChange({
                          ...draft,
                          dailyTimes: [
                            ...draft.dailyTimes,
                            nextAvailableScheduleTime(draft.dailyTimes),
                          ],
                        })
                      }
                      title={t("添加时间")}
                      type="button"
                    >
                      <Plus size={17} />
                    </button>
                  </div>
                </div>
              </>
            )}
          </div>
        </div>
        <footer>
          <div className="footer-actions">
            <button className="ghost" onClick={onClose} type="button">
              {t("取消")}
            </button>
            <button
              className="primary"
              onClick={() => onSubmit(nextAutoStart)}
              type="button"
            >
              {t("保存")}
            </button>
          </div>
        </footer>
      </section>
    </div>
  );
}

export interface SettingsModalProps {
  autoStart: boolean;
  startMinimizedToTray: boolean;
  idlePowerSavingEnabled: boolean;
  idlePowerSavingMinutes: number;
  autoHideAfterLaunch: boolean;
  autoHideOnBlur: boolean;
  autoSortByLaunchCount: boolean;
  showCardMeta: boolean;
  closeToTray: boolean;
  hotkey: string;
  launchMode: LaunchMode;
  language: Language;
  onLanguageChange: (language: Language) => void;
  onClose: () => void;
  onSubmit: (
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
  ) => void;
}

export function SettingsModal({
  autoStart,
  startMinimizedToTray,
  idlePowerSavingEnabled,
  idlePowerSavingMinutes,
  autoHideAfterLaunch,
  autoHideOnBlur,
  autoSortByLaunchCount,
  closeToTray,
  hotkey,
  launchMode,
  language,
  onLanguageChange,
  onClose,
  onSubmit,
  showCardMeta,
}: SettingsModalProps) {
  const t = useTranslation();
  const [nextHotkey, setNextHotkey] = useState(hotkey);
  const [nextCloseToTray, setNextCloseToTray] = useState(closeToTray);
  const [nextAutoStart, setNextAutoStart] = useState(autoStart);
  const [nextStartMinimizedToTray, setNextStartMinimizedToTray] =
    useState(startMinimizedToTray);
  const [nextIdlePowerSavingEnabled, setNextIdlePowerSavingEnabled] = useState(
    idlePowerSavingEnabled,
  );
  const [nextIdlePowerSavingMinutes, setNextIdlePowerSavingMinutes] = useState(
    idlePowerSavingMinutes,
  );
  const [nextAutoHideAfterLaunch, setNextAutoHideAfterLaunch] =
    useState(autoHideAfterLaunch);
  const [nextAutoHideOnBlur, setNextAutoHideOnBlur] = useState(autoHideOnBlur);
  const [nextAutoSortByLaunchCount, setNextAutoSortByLaunchCount] = useState(
    autoSortByLaunchCount,
  );
  const [nextShowCardMeta, setNextShowCardMeta] = useState(showCardMeta);
  const [nextLaunchMode, setNextLaunchMode] = useState<LaunchMode>(launchMode);
  const [nextLanguage, setNextLanguage] = useState<Language>(language);
  const [capturingHotkey, setCapturingHotkey] = useState(false);
  const [availableUpdate, setAvailableUpdate] = useState<UpdateInfo | null>(
    null,
  );
  const [updateError, setUpdateError] = useState("");
  const updateRequest = useRef(0);
  const [updateStatus, setUpdateStatus] = useState<
    "checking" | "current" | "available" | "downloading" | "error"
  >("checking");

  useEffect(() => {
    void refreshUpdate();
    return () => {
      updateRequest.current += 1;
    };
  }, []);

  async function refreshUpdate() {
    const request = ++updateRequest.current;
    const startedAt = Date.now();
    setUpdateStatus("checking");
    setUpdateError("");
    try {
      const update = await checkForUpdate();
      const remaining = UPDATE_CHECK_FEEDBACK_MS - (Date.now() - startedAt);
      if (remaining > 0)
        await new Promise<void>((resolve) =>
          window.setTimeout(resolve, remaining),
        );
      if (request !== updateRequest.current) return;
      setAvailableUpdate(update);
      setUpdateStatus(update ? "available" : "current");
    } catch (error) {
      const remaining = UPDATE_CHECK_FEEDBACK_MS - (Date.now() - startedAt);
      if (remaining > 0)
        await new Promise<void>((resolve) =>
          window.setTimeout(resolve, remaining),
        );
      if (request !== updateRequest.current) return;
      setAvailableUpdate(null);
      setUpdateError(String(error));
      setUpdateStatus("error");
    }
  }

  async function handleUpdate() {
    if (!availableUpdate) {
      void refreshUpdate();
      return;
    }
    const request = ++updateRequest.current;
    setUpdateStatus("downloading");
    setUpdateError("");
    try {
      await installUpdate(availableUpdate.version);
      if (request !== updateRequest.current) return;
      setUpdateStatus("available");
    } catch (error) {
      if (request !== updateRequest.current) return;
      setUpdateError(String(error));
      setUpdateStatus("error");
    }
  }

  const displayedUpdateVersion =
    availableUpdate?.version.replace(/^v/i, "").replace(/\.0$/, "") ?? "";
  const updateLabel =
    updateStatus === "checking"
      ? "检测中..."
      : updateStatus === "downloading"
        ? "正在打开下载页..."
        : updateStatus === "available"
          ? `发现新版本 ${displayedUpdateVersion}，前往下载`
          : updateStatus === "current"
            ? "已是最新版"
            : "检测失败，重试";
  const updateTitle =
    updateError ||
    availableUpdate?.notes ||
    (updateStatus === "current" ? "当前已是最新版，点击再次检测" : "检查更新");

  function captureHotkey(event: React.KeyboardEvent<HTMLButtonElement>) {
    event.preventDefault();
    const key = event.key === " " ? "Space" : event.key;
    if (key === "Escape") {
      setCapturingHotkey(false);
      return;
    }
    if (["Control", "Shift", "Alt", "Meta"].includes(key)) return;
    const parts = [
      event.ctrlKey ? "Ctrl" : "",
      event.altKey ? "Alt" : "",
      event.shiftKey ? "Shift" : "",
      event.metaKey ? "Super" : "",
      key.length === 1 ? key.toUpperCase() : key,
    ].filter(Boolean);
    setNextHotkey(parts.join("+") || DEFAULT_HOTKEY);
    setCapturingHotkey(false);
  }

  return (
    <div className="modal-backdrop">
      <section className="modal settings-modal">
        <header>
          <h2>{nextLanguage === "en" ? "Settings" : t("设置")}</h2>
          <button
            onClick={onClose}
            title={t(nextLanguage === "en" ? "Close" : "关闭")}
            type="button"
          >
            <X size={18} />
          </button>
        </header>
        <div className="settings-body">
          <label>
            <span>{nextLanguage === "en" ? "Language" : t("界面语言")}</span>
            <select
              value={nextLanguage}
              onChange={(event) => {
                const language = event.target.value as Language;
                setNextLanguage(language);
                onLanguageChange(language);
              }}
            >
              <option value="en">English</option>
              <option value="zh">{t("简体中文")}</option>
            </select>
          </label>
          <label className="check-row">
            <input
              checked={nextAutoStart}
              onChange={(event) => setNextAutoStart(event.target.checked)}
              type="checkbox"
            />
            {t("开机启动")}
          </label>
          <label className="check-row">
            <input
              checked={nextStartMinimizedToTray}
              onChange={(event) =>
                setNextStartMinimizedToTray(event.target.checked)
              }
              type="checkbox"
            />
            {t("开机启动后最小化到托盘")}
          </label>
          <label className="check-row idle-power-row">
            <input
              checked={nextIdlePowerSavingEnabled}
              onChange={(event) =>
                setNextIdlePowerSavingEnabled(event.target.checked)
              }
              type="checkbox"
            />
            <span>{t("鼠标或键盘空闲后自动节能")}</span>
            <input
              aria-label={t("空闲多久后开启节能（分钟）")}
              disabled={!nextIdlePowerSavingEnabled}
              max={1440}
              min={1}
              onChange={(event) => {
                const value = Number(event.target.value);
                if (Number.isFinite(value))
                  setNextIdlePowerSavingMinutes(
                    Math.min(1440, Math.max(1, Math.floor(value || 1))),
                  );
              }}
              type="number"
              value={nextIdlePowerSavingMinutes}
            />
            <span className="idle-power-unit">{t("分钟")}</span>
          </label>
          <label className="check-row">
            <input
              checked={nextCloseToTray}
              onChange={(event) => setNextCloseToTray(event.target.checked)}
              type="checkbox"
            />
            {t("关闭窗口时最小化到托盘")}
          </label>
          <label className="check-row">
            <input
              checked={nextAutoHideAfterLaunch}
              onChange={(event) =>
                setNextAutoHideAfterLaunch(event.target.checked)
              }
              type="checkbox"
            />
            {t("运行程序后自动关闭主窗口")}
          </label>
          <label className="check-row">
            <input
              checked={nextAutoHideOnBlur}
              onChange={(event) => setNextAutoHideOnBlur(event.target.checked)}
              type="checkbox"
            />
            {t("失去焦点后关闭主窗口")}
          </label>
          <label className="check-row">
            <input
              checked={nextAutoSortByLaunchCount}
              onChange={(event) =>
                setNextAutoSortByLaunchCount(event.target.checked)
              }
              type="checkbox"
            />
            {t("按打开次数自动排序")}
          </label>
          <label className="check-row">
            <input
              checked={nextShowCardMeta}
              onChange={(event) => setNextShowCardMeta(event.target.checked)}
              type="checkbox"
            />
            {t("显示卡片分组与类型")}
          </label>
          <label>
            <span>{t("启动方式")}</span>
            <div className="segmented">
              <button
                className={nextLaunchMode === "single" ? "active" : ""}
                onClick={() => setNextLaunchMode("single")}
                type="button"
              >
                {t("单击启动")}
              </button>
              <button
                className={nextLaunchMode === "double" ? "active" : ""}
                onClick={() => setNextLaunchMode("double")}
                type="button"
              >
                {t("双击启动")}
              </button>
            </div>
          </label>
          <label>
            <span>
              <Keyboard size={17} />
              {t("全局热键")}
            </span>
            <button
              className={`hotkey-capture ${capturingHotkey ? "capturing" : ""}`}
              onBlur={() => setCapturingHotkey(false)}
              onClick={() => setCapturingHotkey(true)}
              onKeyDown={captureHotkey}
              type="button"
            >
              {capturingHotkey
                ? t("请按下快捷键...")
                : nextHotkey || DEFAULT_HOTKEY}
            </button>
          </label>
        </div>
        <footer className="settings-footer">
          <div className="settings-about">
            <span className="settings-version">
              {t("版本")}
              {APP_VERSION}
            </span>
            <button
              className="update-link"
              disabled={
                updateStatus === "checking" || updateStatus === "downloading"
              }
              onClick={() => void handleUpdate()}
              title={t(updateTitle)}
              type="button"
            >
              {updateStatus === "downloading" || updateStatus === "checking" ? (
                <RefreshCw className="spinning" size={14} />
              ) : updateStatus === "available" ? (
                <Download size={14} />
              ) : (
                <RefreshCw size={14} />
              )}
              <span aria-live="polite">{t(updateLabel)}</span>
            </button>
          </div>
          <div className="footer-actions">
            <button className="ghost" onClick={onClose} type="button">
              {nextLanguage === "en" ? "Cancel" : t("取消")}
            </button>
            <button
              className="primary"
              onClick={() =>
                onSubmit(
                  nextHotkey.trim() || DEFAULT_HOTKEY,
                  nextCloseToTray,
                  nextAutoStart,
                  nextStartMinimizedToTray,
                  nextIdlePowerSavingEnabled,
                  nextIdlePowerSavingMinutes,
                  nextAutoHideAfterLaunch,
                  nextAutoHideOnBlur,
                  nextAutoSortByLaunchCount,
                  nextShowCardMeta,
                  nextLaunchMode,
                  nextLanguage,
                )
              }
              type="button"
            >
              {nextLanguage === "en" ? "Save" : t("保存")}
            </button>
          </div>
        </footer>
      </section>
    </div>
  );
}
