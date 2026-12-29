import { Cpu, Disc3, FolderCode, Gamepad2, Globe, Monitor, Shield, Sparkles } from 'lucide-react';
import type { LauncherType } from '../types/arcus';

export function StoreIcon({
  store,
  className = 'h-4 w-4',
}: {
  store: LauncherType;
  className?: string;
}) {
  switch (store) {
    case 'steam':
      return <Disc3 className={className} />;
    case 'epic':
      return <Shield className={className} />;
    case 'gog':
      return <Sparkles className={className} />;
    case 'ea':
      return <Globe className={className} />;
    case 'xbox':
      return <Gamepad2 className={className} />;
    case 'ubisoft':
      return <Monitor className={className} />;
    case 'emulator':
      return <Cpu className={className} />;
    default:
      return <FolderCode className={className} />;
  }
}

export function StoreBadge({ store, size = 'md' }: { store: LauncherType; size?: 'sm' | 'md' | 'lg' }) {
  const palette: Record<LauncherType, string> = {
    steam: 'bg-sky-500/15 text-sky-300 border-sky-400/25',
    epic: 'bg-slate-200/10 text-slate-200 border-white/15',
    gog: 'bg-purple-500/15 text-purple-300 border-purple-400/25',
    ea: 'bg-rose-500/15 text-rose-300 border-rose-400/25',
    xbox: 'bg-emerald-500/15 text-emerald-300 border-emerald-400/25',
    ubisoft: 'bg-blue-500/15 text-blue-300 border-blue-400/25',
    emulator: 'bg-[#06C8C8]/15 text-[#2DD4BF] border-[#06C8C8]/30',
    custom: 'bg-amber-500/15 text-amber-300 border-amber-400/25',
  };
  const dim = size === 'lg' ? 'h-10 w-10 rounded-none' : size === 'sm' ? 'h-6 w-6 rounded-none' : 'h-8 w-8 rounded-none';
  const iconDim = size === 'lg' ? 'h-5 w-5' : size === 'sm' ? 'h-3.5 w-3.5' : 'h-4 w-4';
  return (
    <span className={`inline-flex shrink-0 items-center justify-center border ${dim} ${palette[store]}`}>
      <StoreIcon store={store} className={iconDim} />
    </span>
  );
}
