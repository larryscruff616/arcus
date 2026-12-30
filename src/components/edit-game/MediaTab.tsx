import {
  FolderOpen,
  Image as ImageIcon,
  Link2,
  Search,
  Trash2,
  X,
} from 'lucide-react';
import { toAssetUrl } from '../../lib/artwork';
import { FallbackImg } from './PortalDropdown';

export type SupportedArtworkKind = 'poster' | 'hero' | 'logo';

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
  return (
    <div className="space-y-3">
      {/* Inline URL input prompt */}
      {urlPromptKind && (
        <div className="flex items-center gap-2 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/10 p-2.5">
          <Link2 className="h-4 w-4 shrink-0 text-[#2DD4BF]" />
          <input
            disabled={downloadingUrl}
            value={urlInput}
            onChange={(e) => setUrlInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                e.stopPropagation();
                void handleApplyUrl();
              }
            }}
            placeholder={`Paste HTTPS image URL for ${
              urlPromptKind === 'poster'
                ? 'cover art'
                : urlPromptKind === 'hero'
                ? 'background image'
                : 'clear logo'
            }...`}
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
        {/* Left column: Cover Art */}
        <div className="space-y-3">
          <div className="space-y-2">
            <span className="block text-[11px] font-medium text-slate-400">
              Cover Art
            </span>
            <div className="aspect-[264/374] overflow-hidden rounded-none border border-white/10 bg-[#0E1015]">
              <FallbackImg
                src={posterPath ? toAssetUrl(posterPath) : null}
                alt="Cover art preview"
                className="h-full w-full object-contain"
                fallback={
                  <div className="flex h-full items-center justify-center text-slate-600">
                    <ImageIcon className="h-6 w-6" />
                  </div>
                }
              />
            </div>
            <div className="flex flex-wrap gap-1.5">
              <button
                type="button"
                disabled={saving || downloadingUrl}
                onClick={() => setMediaSearchKind('poster')}
                className="flex items-center gap-1 rounded-none border border-[#06C8C8]/35 bg-[#06C8C8]/10 px-2.5 py-1.5 text-[11px] font-medium text-[#2DD4BF] hover:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Search className="h-3 w-3" /> Search
              </button>
              <button
                type="button"
                disabled={saving || downloadingUrl}
                onClick={() => openUrlPrompt('poster')}
                className="flex items-center gap-1 rounded-none border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Link2 className="h-3 w-3" /> From URL
              </button>
              <button
                type="button"
                disabled={saving || downloadingUrl}
                onClick={() => void handleLocalFile('poster')}
                className="flex items-center gap-1 rounded-none border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <FolderOpen className="h-3 w-3" /> Local File
              </button>
              {posterPath && (
                <button
                  type="button"
                  disabled={saving || downloadingUrl}
                  onClick={() => setPosterPath(null)}
                  className="flex items-center gap-1 rounded-none border border-rose-500/25 bg-rose-500/10 px-2.5 py-1.5 text-[11px] text-rose-300 hover:bg-rose-500/20 disabled:cursor-not-allowed disabled:opacity-50"
                >
                  <Trash2 className="h-3 w-3" /> Clear
                </button>
              )}
            </div>
          </div>
        </div>

        {/* Right column: Background Image (16:9) + Clear Logo */}
        <div className="space-y-5">
          <div className="space-y-2.5">
            <span className="block text-[11px] font-medium text-slate-400">
              Background Image (16:9)
            </span>
            <div className="aspect-video overflow-hidden rounded-none border border-white/10 bg-[#0E1015]">
              <FallbackImg
                src={heroPath ? toAssetUrl(heroPath) : null}
                alt="Background image preview"
                className="h-full w-full object-cover"
                fallback={
                  <div className="flex h-full items-center justify-center text-xs text-slate-600">
                    No background image set
                  </div>
                }
              />
            </div>
            <div className="flex flex-wrap gap-2">
              <button
                type="button"
                disabled={saving || downloadingUrl}
                onClick={() => setMediaSearchKind('hero')}
                className="flex items-center gap-1.5 rounded-none border border-[#06C8C8]/35 bg-[#06C8C8]/10 px-3 py-1.5 text-[11px] font-medium text-[#2DD4BF] hover:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Search className="h-3 w-3" /> Search
              </button>
              <button
                type="button"
                disabled={saving || downloadingUrl}
                onClick={() => openUrlPrompt('hero')}
                className="flex items-center gap-1.5 rounded-none border border-white/10 bg-[#1A202E] px-3 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Link2 className="h-3 w-3" /> From URL
              </button>
              <button
                type="button"
                disabled={saving || downloadingUrl}
                onClick={() => void handleLocalFile('hero')}
                className="flex items-center gap-1.5 rounded-none border border-white/10 bg-[#1A202E] px-3 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <FolderOpen className="h-3 w-3" /> Local File
              </button>
              {heroPath && (
                <button
                  type="button"
                  disabled={saving || downloadingUrl}
                  onClick={() => setHeroPath(null)}
                  className="flex items-center gap-1.5 rounded-none border border-rose-500/25 bg-rose-500/10 px-3 py-1.5 text-[11px] text-rose-300 hover:bg-rose-500/20 disabled:cursor-not-allowed disabled:opacity-50"
                >
                  <Trash2 className="h-3 w-3" /> Clear
                </button>
              )}
            </div>
          </div>

          <div className="space-y-2.5">
            <span className="block text-[11px] font-medium text-slate-400">
              Clear Logo
            </span>
            <div className="flex h-20 items-center justify-center overflow-hidden rounded-none border border-white/10 bg-[#0E1015] px-4">
              <FallbackImg
                src={logoPath ? toAssetUrl(logoPath) : null}
                alt="Clear logo preview"
                className="max-h-12 w-auto object-contain"
                fallback={
                  <span className="text-xs text-slate-600">No clear logo set</span>
                }
              />
            </div>
            <div className="flex flex-wrap gap-2">
              <button
                type="button"
                disabled={saving || downloadingUrl}
                onClick={() => setMediaSearchKind('logo')}
                className="flex items-center gap-1.5 rounded-none border border-[#06C8C8]/35 bg-[#06C8C8]/10 px-3 py-1.5 text-[11px] font-medium text-[#2DD4BF] hover:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Search className="h-3 w-3" /> Search
              </button>
              <button
                type="button"
                disabled={saving || downloadingUrl}
                onClick={() => openUrlPrompt('logo')}
                className="flex items-center gap-1.5 rounded-none border border-white/10 bg-[#1A202E] px-3 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Link2 className="h-3 w-3" /> From URL
              </button>
              <button
                type="button"
                disabled={saving || downloadingUrl}
                onClick={() => void handleLocalFile('logo')}
                className="flex items-center gap-1.5 rounded-none border border-white/10 bg-[#1A202E] px-3 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <FolderOpen className="h-3 w-3" /> Local File
              </button>
              {logoPath && (
                <button
                  type="button"
                  disabled={saving || downloadingUrl}
                  onClick={() => setLogoPath(null)}
                  className="flex items-center gap-1.5 rounded-none border border-rose-500/25 bg-rose-500/10 px-3 py-1.5 text-[11px] text-rose-300 hover:bg-rose-500/20 disabled:cursor-not-allowed disabled:opacity-50"
                >
                  <Trash2 className="h-3 w-3" /> Clear
                </button>
              )}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
