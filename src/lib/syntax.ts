import hljs from "highlight.js/lib/core";
import bash from "highlight.js/lib/languages/bash";
import c from "highlight.js/lib/languages/c";
import cpp from "highlight.js/lib/languages/cpp";
import css from "highlight.js/lib/languages/css";
import diff from "highlight.js/lib/languages/diff";
import dockerfile from "highlight.js/lib/languages/dockerfile";
import go from "highlight.js/lib/languages/go";
import ini from "highlight.js/lib/languages/ini";
import java from "highlight.js/lib/languages/java";
import javascript from "highlight.js/lib/languages/javascript";
import json from "highlight.js/lib/languages/json";
import kotlin from "highlight.js/lib/languages/kotlin";
import markdown from "highlight.js/lib/languages/markdown";
import php from "highlight.js/lib/languages/php";
import powershell from "highlight.js/lib/languages/powershell";
import python from "highlight.js/lib/languages/python";
import rust from "highlight.js/lib/languages/rust";
import scss from "highlight.js/lib/languages/scss";
import sql from "highlight.js/lib/languages/sql";
import typescript from "highlight.js/lib/languages/typescript";
import xml from "highlight.js/lib/languages/xml";
import yaml from "highlight.js/lib/languages/yaml";

hljs.registerLanguage("bash", bash);
hljs.registerLanguage("c", c);
hljs.registerLanguage("cpp", cpp);
hljs.registerLanguage("css", css);
hljs.registerLanguage("diff", diff);
hljs.registerLanguage("dockerfile", dockerfile);
hljs.registerLanguage("go", go);
hljs.registerLanguage("ini", ini);
hljs.registerLanguage("java", java);
hljs.registerLanguage("javascript", javascript);
hljs.registerLanguage("json", json);
hljs.registerLanguage("kotlin", kotlin);
hljs.registerLanguage("markdown", markdown);
hljs.registerLanguage("php", php);
hljs.registerLanguage("powershell", powershell);
hljs.registerLanguage("python", python);
hljs.registerLanguage("rust", rust);
hljs.registerLanguage("scss", scss);
hljs.registerLanguage("sql", sql);
hljs.registerLanguage("typescript", typescript);
hljs.registerLanguage("xml", xml);
hljs.registerLanguage("yaml", yaml);

/** Files above these bounds render as instant plain text to keep preview switching responsive. */
export const MAX_HIGHLIGHT_CHARS = 64 * 1024;
export const MAX_HIGHLIGHT_LINES = 2_000;

export type SyntaxLanguage = {
  id: string;
  label: string;
};

export type SyntaxToken = {
  text: string;
  className: string | null;
};

const EXACT_FILENAME_LANGUAGES: Readonly<Record<string, SyntaxLanguage>> = {
  dockerfile: { id: "dockerfile", label: "Dockerfile" },
  containerfile: { id: "dockerfile", label: "Dockerfile" },
  makefile: { id: "bash", label: "Makefile" },
  justfile: { id: "bash", label: "Justfile" },
  jenkinsfile: { id: "java", label: "Groovy" },
  "cargo.lock": { id: "ini", label: "TOML" },
  ".editorconfig": { id: "ini", label: "EditorConfig" },
  ".gitignore": { id: "ini", label: "Git ignore" },
  ".gitattributes": { id: "ini", label: "Git attributes" },
  ".gitmodules": { id: "ini", label: "INI" },
  ".dockerignore": { id: "ini", label: "Docker ignore" },
  ".npmrc": { id: "ini", label: "INI" },
};

const EXTENSION_LANGUAGES: Readonly<Record<string, SyntaxLanguage>> = {
  ts: { id: "typescript", label: "TypeScript" },
  mts: { id: "typescript", label: "TypeScript" },
  cts: { id: "typescript", label: "TypeScript" },
  tsx: { id: "typescript", label: "TSX" },
  js: { id: "javascript", label: "JavaScript" },
  mjs: { id: "javascript", label: "JavaScript" },
  cjs: { id: "javascript", label: "JavaScript" },
  jsx: { id: "javascript", label: "JSX" },
  vue: { id: "xml", label: "Vue" },
  svelte: { id: "xml", label: "Svelte" },
  astro: { id: "xml", label: "Astro" },
  html: { id: "xml", label: "HTML" },
  htm: { id: "xml", label: "HTML" },
  xml: { id: "xml", label: "XML" },
  svg: { id: "xml", label: "SVG" },
  plist: { id: "xml", label: "Plist" },
  xaml: { id: "xml", label: "XAML" },
  css: { id: "css", label: "CSS" },
  scss: { id: "scss", label: "SCSS" },
  sass: { id: "scss", label: "Sass" },
  json: { id: "json", label: "JSON" },
  jsonc: { id: "json", label: "JSONC" },
  webmanifest: { id: "json", label: "JSON" },
  yml: { id: "yaml", label: "YAML" },
  yaml: { id: "yaml", label: "YAML" },
  toml: { id: "ini", label: "TOML" },
  ini: { id: "ini", label: "INI" },
  cfg: { id: "ini", label: "INI" },
  conf: { id: "ini", label: "Config" },
  properties: { id: "ini", label: "Properties" },
  md: { id: "markdown", label: "Markdown" },
  mdx: { id: "markdown", label: "MDX" },
  rs: { id: "rust", label: "Rust" },
  java: { id: "java", label: "Java" },
  kt: { id: "kotlin", label: "Kotlin" },
  kts: { id: "kotlin", label: "Kotlin" },
  py: { id: "python", label: "Python" },
  pyi: { id: "python", label: "Python" },
  go: { id: "go", label: "Go" },
  sh: { id: "bash", label: "Shell" },
  bash: { id: "bash", label: "Bash" },
  zsh: { id: "bash", label: "Zsh" },
  ps1: { id: "powershell", label: "PowerShell" },
  psm1: { id: "powershell", label: "PowerShell" },
  sql: { id: "sql", label: "SQL" },
  diff: { id: "diff", label: "Diff" },
  patch: { id: "diff", label: "Patch" },
  php: { id: "php", label: "PHP" },
  c: { id: "c", label: "C" },
  h: { id: "c", label: "C Header" },
  cc: { id: "cpp", label: "C++" },
  cpp: { id: "cpp", label: "C++" },
  cxx: { id: "cpp", label: "C++" },
  hpp: { id: "cpp", label: "C++ Header" },
};

function baseName(filePath: string): string {
  const normalized = filePath.replace(/\\/g, "/");
  const slash = normalized.lastIndexOf("/");
  return slash >= 0 ? normalized.slice(slash + 1) : normalized;
}

export function detectSyntaxLanguage(filePath: string): SyntaxLanguage | null {
  const name = baseName(filePath);
  const lower = name.toLowerCase();
  const exact = EXACT_FILENAME_LANGUAGES[lower];
  if (exact) {
    return exact;
  }
  if (lower.startsWith("dockerfile.")) {
    return { id: "dockerfile", label: "Dockerfile" };
  }
  const dot = lower.lastIndexOf(".");
  if (dot <= 0 || dot === lower.length - 1) {
    return null;
  }
  return EXTENSION_LANGUAGES[lower.slice(dot + 1)] ?? null;
}

function mapHljsClass(rawClasses: string): string | null {
  const classes = rawClasses.split(/\s+/);
  for (const token of classes) {
    if (!token.startsWith("hljs-")) {
      continue;
    }
    const kind = token.slice("hljs-".length);
    switch (kind) {
      case "comment":
      case "quote":
        return "syn-comment";
      case "keyword":
      case "selector-tag":
      case "doctag":
      case "template-tag":
        return "syn-keyword";
      case "string":
      case "regexp":
      case "template-variable":
        return "syn-string";
      case "number":
      case "literal":
      case "symbol":
      case "bullet":
        return "syn-number";
      case "title":
      case "section":
      case "selector-id":
        return "syn-function";
      case "type":
      case "built_in":
      case "class":
      case "selector-class":
        return "syn-type";
      case "attr":
      case "attribute":
      case "property":
      case "selector-attr":
      case "selector-pseudo":
        return "syn-attr";
      case "variable":
      case "params":
      case "name":
        return "syn-variable";
      case "tag":
        return "syn-tag";
      case "meta":
      case "meta-keyword":
      case "subst":
        return "syn-meta";
      case "addition":
        return "syn-addition";
      case "deletion":
        return "syn-deletion";
      case "punctuation":
      case "operator":
        return "syn-punctuation";
      default:
        break;
    }
  }
  return null;
}

function decodeHtmlEntities(input: string): string {
  return input.replace(
    /&(amp|lt|gt|quot|#x27|#39|#x2F);/g,
    (match, entity: string) => {
      switch (entity) {
        case "amp":
          return "&";
        case "lt":
          return "<";
        case "gt":
          return ">";
        case "quot":
          return '"';
        case "#x27":
        case "#39":
          return "'";
        case "#x2F":
          return "/";
        default:
          return match;
      }
    },
  );
}

/**
 * Converts highlight.js span markup into per-line token arrays without `dangerouslySetInnerHTML`,
 * preserving active token scopes across multi-line comments, strings, and blocks.
 */
export function parseHighlightedLines(html: string): SyntaxToken[][] {
  const lines: SyntaxToken[][] = [[]];
  const stack: (string | null)[] = [];
  const tagPattern = /<span class="([^"]+)">|<\/span>/g;

  const activeClass = (): string | null => {
    for (let i = stack.length - 1; i >= 0; i -= 1) {
      const entry = stack[i];
      if (entry) {
        return entry;
      }
    }
    return null;
  };

  const pushText = (raw: string) => {
    if (!raw) {
      return;
    }
    const decoded = decodeHtmlEntities(raw);
    const parts = decoded.split("\n");
    const className = activeClass();
    for (let index = 0; index < parts.length; index += 1) {
      if (index > 0) {
        lines.push([]);
      }
      const segment = parts[index];
      if (!segment) {
        continue;
      }
      const currentLine = lines[lines.length - 1];
      if (!currentLine) {
        continue;
      }
      const previous = currentLine[currentLine.length - 1];
      if (previous && previous.className === className) {
        previous.text += segment;
      } else {
        currentLine.push({ text: segment, className });
      }
    }
  };

  let cursor = 0;
  for (const match of html.matchAll(tagPattern)) {
    const index = match.index ?? 0;
    if (index > cursor) {
      pushText(html.slice(cursor, index));
    }
    if (match[0] === "</span>") {
      stack.pop();
    } else {
      stack.push(mapHljsClass(match[1] ?? ""));
    }
    cursor = index + match[0].length;
  }
  if (cursor < html.length) {
    pushText(html.slice(cursor));
  }

  return lines;
}

/**
 * Highlights file text into per-line token lists aligned with `splitPreviewLines`.
 * Returns `null` when the language is unknown or the file exceeds performance bounds.
 */
export function highlightCodeLines(
  filePath: string,
  content: string,
): { language: SyntaxLanguage; lines: SyntaxToken[][] } | null {
  if (!content || content.length > MAX_HIGHLIGHT_CHARS) {
    return null;
  }
  const language = detectSyntaxLanguage(filePath);
  if (!language) {
    return null;
  }

  const normalized = content.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  const trimmed = normalized.endsWith("\n")
    ? normalized.slice(0, -1)
    : normalized;
  if (!trimmed) {
    return null;
  }
  const lineCount = trimmed.split("\n").length;
  if (lineCount > MAX_HIGHLIGHT_LINES) {
    return null;
  }

  try {
    const result = hljs.highlight(trimmed, {
      language: language.id,
      ignoreIllegals: true,
    });
    return {
      language,
      lines: parseHighlightedLines(result.value),
    };
  } catch {
    return null;
  }
}
