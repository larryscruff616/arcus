import type { ReactNode } from 'react';
import { FolderOpen, Image as ImageIcon, Link2, Search, Trash2, X } from 'lucide-react';
import { toAssetUrl } from '../../lib/artwork';
import { FallbackImg } from './PortalDropdown';

export type SupportedArtworkKind = 'poster' | 'hero' | 'logo';

interface ArtworkSlotProps {
  kind: SupportedArtworkKind;
  label: string;
  path: string | null;
  disabled: boolean;
  frameClass: string;
  imgClass: string;
  fallback: ReactNode;
  compact?: boolean;
  onSearch: () => void;
  onUrl: () => void;
  onLocal: () => void;
  onClear: () => void;
}

const PROMPT_LABELS: Record<SupportedArtworkKind, string> = {
  poster: 'cover art',
  hero: 'background image',
  logo: 'clear logo',
};

function ArtworkSlot({
  label,
  path,
  disabled,
  frameClass,
  imgClass,
  fallback,
  compact = false,
  onSearch,
  onUrl,
  onLocal,
  onClear,
}: ArtworkSlotProps) {
  const pad = compact ? 'gap-1 px-2.5' : 'gap-1.5 px-3';
  const baseBtn = `flex items-center ${pad} rounded-none border py-1.5 text-[11px] disabled:cursor-not-allowed disabled:opacity-50`;
  return (
    <div className={compact ? 'space-y-2' : 'space-y-2.5'}>
      <span className="block text-[11px] font-medium text-slate-400">{label}</span>
      <div className={`overflow-hidden rounded-none border border-white/10 bg-[#0E1015] ${frameClass}`}>
        <FallbackImg src={path ? toAssetUrl(path) : null} alt={`${label} preview`} className={imgClass} fallback={fallback} />
      </div>
      <div className={`flex flex-wrap ${compact ? 'gap-1.5' : 'gap-2'}`}>
        <button
          type="button"
          disabled={disabled}
          onClick={onSearch}
          className={`${baseBtn} border-[#06C8C8]/35 bg-[#06C8C8]/10 font-medium text-[#2DD4BF] hover:border-[#06C8C8]/60`}
        >
          <Search className="h-3 w-3" /> Search
        </button>
        <button
          type="button"
          disabled={disabled}
          onClick={onUrl}
          className={`${baseBtn} border-white/10 bg-[#1A202E] text-slate-200 hover:border-[#06C8C8]/50`}
        >
          <Link2 className="h-3 w-3" /> From URL
        </button>
        <button
          type="button"
          disabled={disabled}
          onClick={onLocal}
          className={`${baseBtn} border-white/10 bg-[#1A202E] text-slate-200 hover:border-[#06C8C8]/50`}
        >
          <FolderOpen className="h-3 w-3" /> Local File
        </button>
        {path && (
          <button
            type="button"
            disabled={disabled}
            onClick={onClear}
            className={`${baseBtn} border-rose-500/25 bg-rose-500/10 text-rose-300 hover:bg-rose-500/20`}
          >
            <Trash2 className="h-3 w-3" /> Clear
          </button>
        )}
      </div>
    </div>
  );
}

interface MediaTabProps {
  saving: boolean;
  downloadingUrl: boolean;
  urlPromptKind: SupportedArtworkKind | null;
  urlInput: string;
  setUrlInput: (val: string) => void;
  setUrlPromptKind: (kind: SupportedArtworkKind | null) => void;
  openUrlPrompt: (kind: SupportedArtworkKind) => void;
  handleApplyUrl: () => Promise<void>;
  handleLocalFile: (kind: SupportedArtworkKind) => Promise<void>;
  setMediaSearchKind: (kind: SupportedArtworkKind | null) => void;
  posterPath: string | null;
  setPosterPath: (val: string | null) => void;
  heroPath: string | null;
  setHeroPath: (val: string | null) => void;
  logoPath: string | null;
  setLogoPath: (val: string | null) => void;
}

export function MediaTab({
  saving,
  downloadingUrl,
  urlPromptKind,
  urlInput,
  setUrlInput,
  setUrlPromptKind,
  openUrlPrompt,
  handleApplyUrl,
  handleLocalFile,
  setMediaSearchKind,
  posterPath,
  setPosterPath,
  heroPath,
  setHeroPath,
  logoPath,
  setLogoPath,
}: MediaTabProps) {
  const disabled = saving || downloadingUrl;
  const slotProps = (kind: SupportedArtworkKind, onClear: () => void) => ({
    kind,
    disabled,
    onSearch: () => setMediaSearchKind(kind),
    onUrl: () => openUrlPrompt(kind),
    onLocal: () => void handleLocalFile(kind),
    onClear,
  });

  return (
    <div className="space-y-3">
      {urlPromptKind && (
        <div className="flex items-center gap-2 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/10 p-2.5">
          <Link2 className="h-4 w-4 shrink-0 text-[#2DD4BF]" />
          <input
            disabled={downloadingUrl}
            value={urlInput}
            onChange={(e) => setUrlInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key !== 'Enter') return;
              e.preventDefault();
              e.stopPropagation();
              void handleApplyUrl();
            }}
            placeholder={`Paste HTTPS image URL for ${PROMPT_LABELS[urlPromptKind]}...`}
            className="flex-1 rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
          />
          <button
            type="button"
            disabled={downloadingUrl || !urlInput.trim()}
            onClick={() => void handleApplyUrl()}
            className="rounded-none bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50"
          >
            {downloadingUrl ? 'Downloading...' : 'Download'}
          </button>
          <button
            type="button"
            disabled={downloadingUrl}
            onClick={() => {
              setUrlPromptKind(null);
              setUrlInput('');
            }}
            className="rounded-none p-1 text-slate-400 hover:text-white disabled:cursor-not-allowed disabled:opacity-45"
            aria-label="Close URL prompt"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      )}

      <div className="grid grid-cols-1 gap-4 md:grid-cols-[220px_1fr]">
        <ArtworkSlot
          {...slotProps('poster', () => setPosterPath(null))}
          label="Cover Art"
          path={posterPath}
          compact
          frameClass="aspect-[264/374]"
          imgClass="h-full w-full object-contain"
          fallback={
            <div className="flex h-full items-center justify-center text-slate-600">
              <ImageIcon className="h-6 w-6" />
            </div>
          }
        />

        <div className="space-y-5">
          <ArtworkSlot
            {...slotProps('hero', () => setHeroPath(null))}
            label="Background Image (16:9)"
            path={heroPath}
            frameClass="aspect-video"
            imgClass="h-full w-full object-cover"
            fallback={
              <div className="flex h-full items-center justify-center text-xs text-slate-600">
                No background image set
              </div>
            }
          />
          <ArtworkSlot
            {...slotProps('logo', () => setLogoPath(null))}
            label="Clear Logo"
            path={logoPath}
            frameClass="flex h-20 items-center justify-center px-4"
            imgClass="max-h-12 w-auto object-contain"
            fallback={<span className="text-xs text-slate-600">No clear logo set</span>}
          />
        </div>
      </div>
    </div>
  );
}
