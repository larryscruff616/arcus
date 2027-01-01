import { Cpu, Disc3, FolderCode, Gamepad2, Globe, Monitor, Shield, Sparkles, type LucideIcon } from 'lucide-react';
import type { LauncherType } from '../types/arcus';

const STORE_ICONS: Record<LauncherType, LucideIcon> = {
  steam: Disc3,
  epic: Shield,
  gog: Sparkles,
  ea: Globe,
  xbox: Gamepad2,
  ubisoft: Monitor,
  emulator: Cpu,
  custom: FolderCode,
};

export function StoreIcon({ store, className = 'h-4 w-4' }: { store: LauncherType; className?: string }) {
  const Icon = STORE_ICONS[store] ?? FolderCode;
  return <Icon className={className} />;
}
