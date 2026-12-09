export type FileIconKind =
  | "typescript"
  | "tsx"
  | "javascript"
  | "jsx"
  | "vue"
  | "rust"
  | "java"
  | "kotlin"
  | "python"
  | "go"
  | "html"
  | "css"
  | "json"
  | "package"
  | "yaml"
  | "toml"
  | "markdown"
  | "shell"
  | "docker"
  | "git"
  | "sql"
  | "test"
  | "image"
  | "lockfile"
  | "default";

const IMAGE_EXTENSIONS = new Set([
  "png",
  "jpg",
  "jpeg",
  "gif",
  "webp",
  "ico",
  "avif",
  "bmp",
  "icns",
]);

const LOCK_FILENAMES = new Set([
  "pnpm-lock.yaml",
  "package-lock.json",
  "yarn.lock",
  "bun.lock",
  "bun.lockb",
  "cargo.lock",
  "poetry.lock",
  "uv.lock",
  "composer.lock",
  "gemfile.lock",
  "gradle.lockfile",
]);

export function classifyFileIcon(name: string): FileIconKind {
  const lower = name.toLowerCase();

  if (lower === "package.json") {
    return "package";
  }
  if (LOCK_FILENAMES.has(lower)) {
    return "lockfile";
  }
  if (
    lower === "dockerfile" ||
    lower === "containerfile" ||
    lower.startsWith("dockerfile.") ||
    lower.startsWith("docker-compose.") ||
    lower === "compose.yml" ||
    lower === "compose.yaml"
  ) {
    return "docker";
  }
  if (
    lower === ".gitignore" ||
    lower === ".gitattributes" ||
    lower === ".gitmodules" ||
    lower === ".gitkeep"
  ) {
    return "git";
  }
  if (lower === "cargo.toml") {
    return "rust";
  }
  if (
    /\.(test|spec)\.[a-z0-9]+$/i.test(lower) ||
    /_test\.(go|py|rs)$/i.test(lower)
  ) {
    return "test";
  }

  const dot = lower.lastIndexOf(".");
  if (dot <= 0 || dot === lower.length - 1) {
    return "default";
  }
  const ext = lower.slice(dot + 1);

  if (IMAGE_EXTENSIONS.has(ext)) {
    return "image";
  }
  switch (ext) {
    case "ts":
    case "mts":
    case "cts":
      return "typescript";
    case "tsx":
      return "tsx";
    case "js":
    case "mjs":
    case "cjs":
      return "javascript";
    case "jsx":
      return "jsx";
    case "vue":
      return "vue";
    case "rs":
      return "rust";
    case "java":
      return "java";
    case "kt":
    case "kts":
      return "kotlin";
    case "py":
    case "pyi":
      return "python";
    case "go":
      return "go";
    case "html":
    case "htm":
    case "xml":
    case "svg":
    case "svelte":
    case "astro":
      return "html";
    case "css":
    case "scss":
    case "sass":
    case "less":
      return "css";
    case "json":
    case "jsonc":
    case "webmanifest":
      return "json";
    case "yml":
    case "yaml":
      return "yaml";
    case "toml":
    case "ini":
    case "cfg":
    case "conf":
    case "properties":
      return "toml";
    case "md":
    case "mdx":
      return "markdown";
    case "sh":
    case "bash":
    case "zsh":
    case "ps1":
    case "psm1":
    case "cmd":
    case "bat":
      return "shell";
    case "sql":
      return "sql";
    default:
      return "default";
  }
}
