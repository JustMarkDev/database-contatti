import { HugeiconsIcon, type IconSvgElement } from "@hugeicons/react";
import {
  AiBrain01Icon,
  AiSparklesIcon,
  ArrowLeft01Icon,
  ArrowRight01Icon,
  BanIcon,
  Delete02Icon,
  Download01Icon,
  FolderOpenIcon,
  Mail01Icon,
  File01Icon,
  FilterIcon,
  PlusSignIcon,
  PencilEdit02Icon,
  ViewIcon,
  PauseIcon,
  PlayIcon,
  Search01Icon,
  Settings01Icon,
  StopIcon,
  Upload01Icon,
  UserMultipleIcon,
} from "@hugeicons/core-free-icons";

export type IconName =
  | "contacts"
  | "mail"
  | "ai"
  | "blacklist"
  | "collapse"
  | "expand"
  | "settings"
  | "upload"
  | "sparkle"
  | "pause"
  | "play"
  | "stop"
  | "search"
  | "view"
  | "delete"
  | "download"
  | "file"
  | "edit"
  | "folder"
  | "filter"
  | "plus"
  | "back";

const icons: Record<IconName, IconSvgElement> = {
  contacts: UserMultipleIcon,
  mail: Mail01Icon,
  ai: AiBrain01Icon,
  blacklist: BanIcon,
  collapse: ArrowLeft01Icon,
  expand: ArrowRight01Icon,
  settings: Settings01Icon,
  upload: Upload01Icon,
  sparkle: AiSparklesIcon,
  pause: PauseIcon,
  play: PlayIcon,
  stop: StopIcon,
  search: Search01Icon,
  view: ViewIcon,
  delete: Delete02Icon,
  download: Download01Icon,
  file: File01Icon,
  edit: PencilEdit02Icon,
  folder: FolderOpenIcon,
  filter: FilterIcon,
  plus: PlusSignIcon,
  back: ArrowLeft01Icon,
};

export function Icon({
  name,
  size = 18,
  strokeWidth = 1.5,
  className = "icon",
}: {
  name: IconName;
  size?: number;
  strokeWidth?: number;
  className?: string;
}) {
  return (
    <HugeiconsIcon
      icon={icons[name]}
      size={size}
      strokeWidth={strokeWidth}
      color="currentColor"
      className={className}
      aria-hidden="true"
    />
  );
}
