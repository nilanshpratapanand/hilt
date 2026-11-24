import {
  createElement,
  Zap,
  Info,
  Play,
  FolderPlus,
  FolderOpen,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  House,
  Search,
  Minus,
  Square,
  X,
  Ellipsis,
  SlidersHorizontal,
  Library,
  Plus,
  Gamepad2,
  TriangleExclamationPoint,
  CircleCheck,
  CircleX,
  Package,
  RefreshCw,
  Trash2,
  ExternalLink,
  Upload,
  Layers,
  Files,
  Puzzle,
  FileCode,
  Archive,
  Check,
  LoaderCircle,
  Download,
  Sparkles,
  Link,
  Gauge,
  Pause,
  Magnet,
  HardDrive,
  Rss,
  Volume2,
  VolumeX,
  type IconNode,
} from 'lucide';

const icons = {
  zap: Zap,
  info: Info,
  play: Play,
  folderPlus: FolderPlus,
  folderOpen: FolderOpen,
  chevronDown: ChevronDown,
  chevronLeft: ChevronLeft,
  chevronRight: ChevronRight,
  home: House,
  search: Search,
  minus: Minus,
  square: Square,
  x: X,
  dots: Ellipsis,
  sliders: SlidersHorizontal,
  library: Library,
  plus: Plus,
  gamepad: Gamepad2,
  warn: TriangleExclamationPoint,
  ok: CircleCheck,
  no: CircleX,
  package: Package,
  refresh: RefreshCw,
  trash: Trash2,
  external: ExternalLink,
  upload: Upload,
  layers: Layers,
  files: Files,
  puzzle: Puzzle,
  code: FileCode,
  archive: Archive,
  check: Check,
  spinner: LoaderCircle,
  download: Download,
  sparkles: Sparkles,
  link: Link,
  gauge: Gauge,
  pause: Pause,
  magnet: Magnet,
  drive: HardDrive,
  rss: Rss,
  volume: Volume2,
  mute: VolumeX,
} satisfies Record<string, IconNode>;

export type IconName = keyof typeof icons;

export function icon(name: IconName, size = 18, cls = ''): string {
  const el = createElement(icons[name], {
    width: size,
    height: size,
    'stroke-width': 2,
    class: `ic ${cls}`.trim(),
    'aria-hidden': 'true',
  });
  return el.outerHTML;
}

/** Hilt mark: a sword hilt seen face-on (pommel, grip, guard, blade root). */
export function mark(size = 22): string {
  return `<svg class="mark" width="${size}" height="${size}" viewBox="0 0 32 32" aria-hidden="true">
    <circle cx="16" cy="4.5" r="2.6" fill="currentColor"/>
    <rect x="14" y="8" width="4" height="9" rx="1.2" fill="currentColor"/>
    <rect x="5" y="17.5" width="22" height="3.6" rx="1.8" fill="var(--accent)"/>
    <path d="M14.2 22.6h3.6l-.9 8.2h-1.8z" fill="currentColor" opacity=".55"/>
  </svg>`;
}
