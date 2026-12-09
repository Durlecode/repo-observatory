import {
  FileTextIcon,
  FolderIcon,
  FolderOpenIcon,
  Link2Icon,
  LockIcon,
} from "lucide-react";

import type { TreeEntry } from "@/lib/contracts";
import { classifyFileIcon } from "@/lib/file-icons";
import { cn } from "@/lib/utils";

function folderToneClass(name: string): string {
  const lower = name.toLowerCase();
  if (lower === "src" || lower === "src-tauri" || lower === "app") {
    return "text-[var(--cat-blue)]";
  }
  if (
    lower === "test" ||
    lower === "tests" ||
    lower === "__tests__" ||
    lower === "spec"
  ) {
    return "text-[var(--cat-teal)]";
  }
  if (lower === "docs" || lower === "doc") {
    return "text-[var(--cat-sky)]";
  }
  if (lower === "scripts" || lower === "bin") {
    return "text-[var(--cat-green)]";
  }
  if (lower === ".github" || lower === ".vscode" || lower === ".idea") {
    return "text-[var(--cat-mauve)]";
  }
  if (lower === "components" || lower === "ui" || lower === "styles") {
    return "text-[var(--cat-lavender)]";
  }
  return "text-muted-foreground";
}

function SvgGlyph({
  className,
  children,
}: {
  className: string;
  children: React.ReactNode;
}) {
  return (
    <svg
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden
      className={cn("size-3.5 shrink-0", className)}
    >
      {children}
    </svg>
  );
}

/** Minimal Catppuccin-inspired vector glyph for a single filename. */
export function FileGlyph({
  name,
  className,
}: {
  name: string;
  className?: string;
}) {
  const kind = classifyFileIcon(name);
  switch (kind) {
    case "typescript":
      return (
        <SvgGlyph className={cn("text-[var(--cat-blue)]", className)}>
          <rect x="2.25" y="2.25" width="11.5" height="11.5" rx="2" />
          <path d="M5 6.25h3.5M6.75 6.25v4.5" />
          <path d="M11.25 7.1a1.1 1.1 0 0 0-1.1-.85c-.65 0-1.1.38-1.1.9 0 .56.42.82 1.15 1.05.72.22 1.15.52 1.15 1.15 0 .68-.52 1.15-1.25 1.15-.68 0-1.15-.35-1.25-.9" />
        </SvgGlyph>
      );
    case "tsx":
    case "jsx":
      return (
        <SvgGlyph
          className={cn(
            kind === "tsx"
              ? "text-[var(--cat-sky)]"
              : "text-[var(--cat-yellow)]",
            className,
          )}
        >
          <circle cx="8" cy="8" r="1.2" fill="currentColor" stroke="none" />
          <ellipse cx="8" cy="8" rx="6" ry="2.4" />
          <ellipse
            cx="8"
            cy="8"
            rx="6"
            ry="2.4"
            transform="rotate(60 8 8)"
          />
          <ellipse
            cx="8"
            cy="8"
            rx="6"
            ry="2.4"
            transform="rotate(120 8 8)"
          />
        </SvgGlyph>
      );
    case "javascript":
      return (
        <SvgGlyph className={cn("text-[var(--cat-yellow)]", className)}>
          <rect x="2.25" y="2.25" width="11.5" height="11.5" rx="2" />
          <path d="M6.75 6.25v3.4a1.15 1.15 0 0 1-1.95.82" />
          <path d="M11.25 7.1a1.1 1.1 0 0 0-1.1-.85c-.65 0-1.1.38-1.1.9 0 .56.42.82 1.15 1.05.72.22 1.15.52 1.15 1.15 0 .68-.52 1.15-1.25 1.15-.68 0-1.15-.35-1.25-.9" />
        </SvgGlyph>
      );
    case "vue":
      return (
        <SvgGlyph className={cn("text-[var(--cat-green)]", className)}>
          <path d="M2 3.25 8 13.25 14 3.25" />
          <path d="M4.75 3.25 8 8.75 11.25 3.25" />
        </SvgGlyph>
      );
    case "rust":
      return (
        <SvgGlyph className={cn("text-[var(--cat-peach)]", className)}>
          <circle cx="8" cy="8" r="3.4" />
          <path d="M8 2.2v1.4M8 12.4v1.4M2.2 8h1.4M12.4 8h1.4M3.9 3.9l1 1M11.1 11.1l1 1M12.1 3.9l-1 1M4.9 11.1l-1 1" />
        </SvgGlyph>
      );
    case "java":
      return (
        <SvgGlyph className={cn("text-[var(--cat-red)]", className)}>
          <path d="M4 7.5h6.5v3a3.25 3.25 0 0 1-6.5 0v-3Z" />
          <path d="M10.5 8.25h1.25a1.25 1.25 0 0 1 0 2.5H10.5" />
          <path d="M6 4.75c0-.75.75-1 .75-1.75M8.5 4.75c0-.75.75-1 .75-1.75" />
        </SvgGlyph>
      );
    case "kotlin":
      return (
        <SvgGlyph className={cn("text-[var(--cat-mauve)]", className)}>
          <path d="M3 3h10L8 8l5 5H3V3Z" />
        </SvgGlyph>
      );
    case "python":
      return (
        <SvgGlyph className={cn("text-[var(--cat-yellow)]", className)}>
          <path d="M8 2.5c-2.2 0-2.5.95-2.5 2.1V6h5v.75H4.4c-1.15 0-1.9.8-1.9 2.25s.75 2.25 1.9 2.25H5.5" />
          <path d="M8 13.5c2.2 0 2.5-.95 2.5-2.1V10h-5v-.75h6.1c1.15 0 1.9-.8 1.9-2.25s-.75-2.25-1.9-2.25h-1.1" />
        </SvgGlyph>
      );
    case "go":
      return (
        <SvgGlyph className={cn("text-[var(--cat-sky)]", className)}>
          <path d="M6.75 8h2.5v1.5a2.75 2.75 0 1 1 0-3" />
          <circle cx="11.75" cy="8" r="2.25" />
        </SvgGlyph>
      );
    case "html":
      return (
        <SvgGlyph className={cn("text-[var(--cat-peach)]", className)}>
          <path d="M5.5 4.5 2.25 8 5.5 11.5" />
          <path d="M10.5 4.5 13.75 8 10.5 11.5" />
          <path d="M9 3.5 7 12.5" />
        </SvgGlyph>
      );
    case "css":
      return (
        <SvgGlyph className={cn("text-[var(--cat-pink)]", className)}>
          <path d="M6 3 4.5 13M11.5 3 10 13M3 6.25h10.5M2.5 9.75H13" />
        </SvgGlyph>
      );
    case "json":
      return (
        <SvgGlyph className={cn("text-[var(--cat-yellow)]", className)}>
          <path d="M5.5 3.25c-1.1 0-1.5.55-1.5 1.5v1.75c0 .8-.45 1.25-1.25 1.5.8.25 1.25.7 1.25 1.5v1.75c0 .95.4 1.5 1.5 1.5" />
          <path d="M10.5 3.25c1.1 0 1.5.55 1.5 1.5v1.75c0 .8.45 1.25 1.25 1.5-.8.25-1.25.7-1.25 1.5v1.75c0 .95-.4 1.5-1.5 1.5" />
        </SvgGlyph>
      );
    case "package":
      return (
        <SvgGlyph className={cn("text-[var(--cat-green)]", className)}>
          <path d="M8 2.25 13.25 5v6L8 13.75 2.75 11V5L8 2.25Z" />
          <path d="M2.75 5 8 7.75 13.25 5M8 7.75v6" />
        </SvgGlyph>
      );
    case "yaml":
      return (
        <SvgGlyph className={cn("text-[var(--cat-mauve)]", className)}>
          <path d="M3 4.5h3.5M8.5 4.5H13M5 8h3M10 8h3M5 11.5h4.5" />
        </SvgGlyph>
      );
    case "toml":
      return (
        <SvgGlyph className={cn("text-[var(--cat-lavender)]", className)}>
          <path d="M4.25 3.5H3v9h1.25M11.75 3.5H13v9h-1.25" />
          <path d="M6 6h4M8 6v4.5" />
        </SvgGlyph>
      );
    case "markdown":
      return (
        <SvgGlyph className={cn("text-[var(--cat-sky)]", className)}>
          <rect x="2" y="3.5" width="12" height="9" rx="1.5" />
          <path d="M4.5 10V6l1.75 2.25L8 6v4" />
          <path d="M11 6v3.75m0 0-1.25-1.25M11 9.75l1.25-1.25" />
        </SvgGlyph>
      );
    case "shell":
      return (
        <SvgGlyph className={cn("text-[var(--cat-green)]", className)}>
          <path d="M3.25 4.75 6.75 8l-3.5 3.25" />
          <path d="M8.5 11.25h4.25" />
        </SvgGlyph>
      );
    case "docker":
      return (
        <SvgGlyph className={cn("text-[var(--cat-sky)]", className)}>
          <path d="M2.5 8.5h11a3.5 3.5 0 0 1-3.5 3.75H5.75A3.25 3.25 0 0 1 2.5 9V8.5Z" />
          <path d="M4.75 6.25h1.5v2.25h-1.5zM7.25 6.25h1.5v2.25h-1.5zM9.75 6.25h1.5v2.25h-1.5zM7.25 4h1.5v2.25h-1.5z" />
        </SvgGlyph>
      );
    case "git":
      return (
        <SvgGlyph className={cn("text-[var(--cat-peach)]", className)}>
          <circle cx="5" cy="4.25" r="1.5" />
          <circle cx="5" cy="11.75" r="1.5" />
          <circle cx="11.25" cy="6.25" r="1.5" />
          <path d="M5 5.75v4.5M5 9.75c0-2 4.75-1 4.75-2" />
        </SvgGlyph>
      );
    case "sql":
      return (
        <SvgGlyph className={cn("text-[var(--cat-teal)]", className)}>
          <ellipse cx="8" cy="4.25" rx="4.75" ry="1.75" />
          <path d="M3.25 4.25v7.5c0 .97 2.13 1.75 4.75 1.75s4.75-.78 4.75-1.75v-7.5" />
          <path d="M3.25 8c0 .97 2.13 1.75 4.75 1.75S12.75 8.97 12.75 8" />
        </SvgGlyph>
      );
    case "test":
      return (
        <SvgGlyph className={cn("text-[var(--cat-teal)]", className)}>
          <path d="M6 2.75h4M6.75 2.75v3.1L3.6 11.4a1.25 1.25 0 0 0 1.1 1.85h6.6a1.25 1.25 0 0 0 1.1-1.85L9.25 5.85v-3.1" />
          <path d="M5.5 9.5h5" />
        </SvgGlyph>
      );
    case "image":
      return (
        <SvgGlyph className={cn("text-[var(--cat-pink)]", className)}>
          <rect x="2.25" y="2.75" width="11.5" height="10.5" rx="1.75" />
          <circle cx="5.75" cy="6" r="1" fill="currentColor" stroke="none" />
          <path d="M3.5 11.5 6.75 8.25 9 10.5l1.75-1.75 2 2.75" />
        </SvgGlyph>
      );
    case "lockfile":
      return (
        <SvgGlyph className={cn("text-muted-foreground/75", className)}>
          <rect x="3.5" y="7" width="9" height="6.25" rx="1.5" />
          <path d="M5.5 7V5.25a2.5 2.5 0 0 1 5 0V7" />
        </SvgGlyph>
      );
    case "default":
      return (
        <FileTextIcon
          aria-hidden
          className={cn("size-3.5 shrink-0 text-muted-foreground/75", className)}
        />
      );
  }
}

export function FileTreeIcon({
  entry,
  expanded,
}: {
  entry: Pick<TreeEntry, "name" | "kind" | "sensitive">;
  expanded: boolean;
}) {
  if (entry.kind === "dir") {
    const tone = folderToneClass(entry.name);
    return expanded ? (
      <FolderOpenIcon aria-hidden className={cn("size-3.5 shrink-0", tone)} />
    ) : (
      <FolderIcon aria-hidden className={cn("size-3.5 shrink-0", tone)} />
    );
  }
  if (entry.kind === "symlink") {
    return (
      <Link2Icon
        aria-hidden
        className="size-3.5 shrink-0 text-muted-foreground/70"
      />
    );
  }
  if (entry.sensitive) {
    return (
      <LockIcon aria-hidden className="size-3.5 shrink-0 text-warning/80" />
    );
  }
  return <FileGlyph name={entry.name} />;
}
