import type { LauncherItem } from "./types";

export function indexItems(items: LauncherItem[]) {
  const byId = new Map(items.map((item) => [item.id, item]));
  const children = new Map<string, LauncherItem[]>();
  for (const item of items) {
    if (!item.parentId) continue;
    const siblings = children.get(item.parentId) ?? [];
    siblings.push(item);
    children.set(item.parentId, siblings);
  }
  return { byId, children };
}

export function collectDescendantIds(items: LauncherItem[], rootId: string) {
  const { children } = indexItems(items);
  const ids = new Set<string>();
  const pending = [rootId];
  while (pending.length) {
    const id = pending.pop()!;
    if (ids.has(id)) continue;
    ids.add(id);
    for (const child of children.get(id) ?? []) pending.push(child.id);
  }
  return ids;
}

export function folderLabels(folders: LauncherItem[]) {
  const { byId } = indexItems(folders);
  const labels = new Map<string, string>();
  for (const folder of folders) {
    const parts: string[] = [];
    const seen = new Set<string>();
    let current: LauncherItem | undefined = folder;
    while (current && !seen.has(current.id)) {
      seen.add(current.id);
      if (labels.has(current.id)) {
        parts.unshift(labels.get(current.id)!);
        break;
      }
      parts.unshift(current.name);
      current = current.parentId ? byId.get(current.parentId) : undefined;
    }
    labels.set(folder.id, parts.join(" / "));
  }
  return labels;
}

export function launcherIdentity(path: string, args = "") {
  // URLs have case-sensitive paths and queries. Windows filesystem paths do not.
  const target = /^https?:\/\//i.test(path)
    ? path
    : path.replace(/\//g, "\\").toLowerCase();
  return JSON.stringify([target, args.trim()]);
}
