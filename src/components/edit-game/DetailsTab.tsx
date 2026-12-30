import type { RefObject } from 'react';
import { ChevronDown, Layers, Search, X } from 'lucide-react';
import type {
  CompletionStatus,
  ControllerSupport,
  EditionTag,
  Game,
  GenerationRule,
} from '../../types/arcus';
import {
  CONTROLLER_LABELS,
  EDITION_TAG_LABELS,
  STATUS_LABELS,
  toSmartTitleCase,
} from '../../lib/format';
import { CollectionPicker } from '../CollectionPicker';
import { PortalDropdown, type CollectionPickerItem } from './PortalDropdown';

export type TriLock = 'mixed' | 'locked' | 'unlocked';

interface DetailsTabProps {
  isBulk: boolean;
  singleGame: Game | undefined;
  onOpenMetaSearch: () => void;

  title: string;
  initialTitle: string;
  touchedTitle: boolean;
  setTitle: (val: string) => void;
  setTouchedTitle: (val: boolean) => void;

  sortTitle: string;
  initialSortTitle: string;
  touchedSortTitle: boolean;
  setSortTitle: (val: string) => void;
  setTouchedSortTitle: (val: boolean) => void;

  releaseDate: string;
  setReleaseDate: (val: string) => void;
  setTouchedReleaseDate: (val: boolean) => void;

  developer: string;
  initialDev: string;
  devInitMixed: boolean;
  touchedDev: boolean;
  setDeveloper: (val: string) => void;
  setTouchedDev: (val: boolean) => void;

  publisher: string;
  initialPub: string;
  pubInitMixed: boolean;
  touchedPub: boolean;
  setPublisher: (val: string) => void;
  setTouchedPub: (val: boolean) => void;

  franchise: string;
  franchiseLock: TriLock;
  franchiseLockInit: TriLock;
  franchiseLockRef: RefObject<HTMLInputElement | null>;
  franchiseTriggerRef: RefObject<HTMLButtonElement | null>;
  franchiseDropdownOpen: boolean;
  setFranchiseDropdownOpen: (open: boolean) => void;
  handleToggleFranchiseDropdown: () => void;
  selectedFranchiseLabel: string;
  franchiseItems: CollectionPickerItem[];
  setFranchise: (val: string) => void;
  setTouchedFranchise: (val: boolean) => void;
  setFranchiseLock: (val: TriLock) => void;
  setTouchedFranchiseLock: (val: boolean) => void;
  handleSelectFranchise: (name: string) => void;
  handleCreateFranchise: (rawName: string) => void;

  controllerSupport: string;
  ctrlInitMixed: boolean;
  setControllerSupport: (val: string) => void;
  setTouchedCtrl: (val: boolean) => void;

  completionStatus: string;
  statusInitMixed: boolean;
  setCompletionStatus: (val: string) => void;
  setTouchedStatus: (val: boolean) => void;

  generationId: string;
  genInitMixed: boolean;
  autoDetectedGenLabel: string;
  generations: GenerationRule[];
  setGenerationId: (val: string) => void;
  setTouchedGen: (val: boolean) => void;

  editionTag: string;
  editionInitMixed: boolean;
  setEditionTag: (val: string) => void;
  setTouchedEdition: (val: boolean) => void;

  extraGensInitMixed: boolean;
  allowReplaceMixedExtraGens: boolean;
  setAllowReplaceMixedExtraGens: (val: boolean) => void;
  setTouchedExtraGens: (val: boolean) => void;
  setExtraGenerationIds: (val: string[]) => void;
  visibleExtraGenIds: string[];
  availableExtraGenerations: GenerationRule[];
  handleAddExtraGeneration: (genId: string) => void;
  handleRemoveExtraGeneration: (genId: string) => void;

  description: string;
  setDescription: (val: string) => void;
}

export function DetailsTab({
  isBulk,
  singleGame,
  onOpenMetaSearch,
  title,
  initialTitle,
  touchedTitle,
  setTitle,
  setTouchedTitle,
  sortTitle,
  initialSortTitle,
  touchedSortTitle,
  setSortTitle,
  setTouchedSortTitle,
  releaseDate,
  setReleaseDate,
  setTouchedReleaseDate,
  developer,
  initialDev,
  devInitMixed,
  touchedDev,
  setDeveloper,
  setTouchedDev,
  publisher,
  initialPub,
  pubInitMixed,
  touchedPub,
  setPublisher,
  setTouchedPub,
  franchise,
  franchiseLock,
  franchiseLockInit,
  franchiseLockRef,
  franchiseTriggerRef,
  franchiseDropdownOpen,
  setFranchiseDropdownOpen,
  handleToggleFranchiseDropdown,
  selectedFranchiseLabel,
  franchiseItems,
  setFranchise,
  setTouchedFranchise,
  setFranchiseLock,
  setTouchedFranchiseLock,
  handleSelectFranchise,
  handleCreateFranchise,
  controllerSupport,
  ctrlInitMixed,
  setControllerSupport,
  setTouchedCtrl,
  completionStatus,
  statusInitMixed,
  setCompletionStatus,
  setTouchedStatus,
  generationId,
  genInitMixed,
  autoDetectedGenLabel,
  generations,
  setGenerationId,
  setTouchedGen,
  editionTag,
  editionInitMixed,
  setEditionTag,
  setTouchedEdition,
  extraGensInitMixed,
  allowReplaceMixedExtraGens,
  setAllowReplaceMixedExtraGens,
  setTouchedExtraGens,
  setExtraGenerationIds,
  visibleExtraGenIds,
  availableExtraGenerations,
  handleAddExtraGeneration,
  handleRemoveExtraGeneration,
  description,
  setDescription,
}: DetailsTabProps) {
  return (
    <div className="space-y-3">
      {!isBulk && singleGame && (
        <div className="flex justify-end">
          <button
            type="button"
            onClick={onOpenMetaSearch}
            className="flex items-center gap-1.5 rounded-none border border-white/10 bg-[#1A202E] px-2.5 py-1 text-[12px] font-medium text-[#2DD4BF] hover:border-[#06C8C8]/50"
          >
            <Search className="h-3.5 w-3.5" />
            Search Metadata
          </button>
        </div>
      )}

      <label className="block">
        <span className="mb-1 block text-[11px] font-medium text-slate-400">
          Title
        </span>
        <input
          disabled={isBulk}
          value={isBulk ? '' : title}
          placeholder={isBulk ? 'Disabled when editing multiple games' : undefined}
          onChange={(e) => {
            setTitle(e.target.value);
            setTouchedTitle(true);
          }}
          onBlur={() => {
            if (!isBulk && touchedTitle && title.trim() !== initialTitle.trim()) {
              setTitle(toSmartTitleCase(title));
            }
          }}
          className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
        />
      </label>

      <div className="grid grid-cols-2 gap-3">
        <label className="block">
          <span className="mb-1 block text-[11px] font-medium text-slate-400">
            Sort Title
          </span>
          <input
            disabled={isBulk}
            value={isBulk ? '' : sortTitle}
            placeholder={isBulk ? 'Disabled when editing multiple games' : undefined}
            onChange={(e) => {
              setSortTitle(e.target.value);
              setTouchedSortTitle(true);
            }}
            onBlur={() => {
              if (
                !isBulk &&
                touchedSortTitle &&
                sortTitle.trim() !== initialSortTitle.trim()
              ) {
                setSortTitle(toSmartTitleCase(sortTitle));
              }
            }}
            className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
          />
        </label>
        <label className="block">
          <span className="mb-1 block text-[11px] font-medium text-slate-400">
            Release Date
          </span>
          <input
            type={isBulk ? 'text' : 'date'}
            disabled={isBulk}
            value={isBulk ? '' : releaseDate}
            placeholder={isBulk ? 'Disabled when editing multiple games' : undefined}
            onChange={(e) => {
              setReleaseDate(e.target.value);
              setTouchedReleaseDate(true);
            }}
            className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
          />
        </label>
      </div>

      <div className="grid grid-cols-2 gap-3">
        <label className="block">
          <span className="mb-1 block text-[11px] font-medium text-slate-400">
            Developer
          </span>
          <input
            value={developer}
            placeholder={isBulk && devInitMixed ? '— Mixed —' : undefined}
            onChange={(e) => {
              setDeveloper(e.target.value);
              setTouchedDev(true);
            }}
            onBlur={() => {
              if (touchedDev && developer.trim() !== initialDev.trim()) {
                setDeveloper(toSmartTitleCase(developer));
              }
            }}
            className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
          />
        </label>
        <label className="block">
          <span className="mb-1 block text-[11px] font-medium text-slate-400">
            Publisher
          </span>
          <input
            value={publisher}
            placeholder={isBulk && pubInitMixed ? '— Mixed —' : undefined}
            onChange={(e) => {
              setPublisher(e.target.value);
              setTouchedPub(true);
            }}
            onBlur={() => {
              if (touchedPub && publisher.trim() !== initialPub.trim()) {
                setPublisher(toSmartTitleCase(publisher));
              }
            }}
            className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
          />
        </label>
      </div>

      {/* Franchise picker + compact Lock checkbox (Issue #11) */}
      <div className="block">
        <div className="mb-1 flex items-center justify-between gap-2">
          <span className="text-[11px] font-medium text-slate-400">
            Franchise
          </span>
          <label
            title="Never override Franchise on metadata updates"
            className="flex cursor-pointer items-center gap-1.5 text-[11px] font-medium text-slate-400 select-none hover:text-slate-200"
          >
            <input
              ref={franchiseLockRef}
              type="checkbox"
              checked={franchiseLock === 'locked'}
              onChange={(e) => {
                setFranchiseLock(e.target.checked ? 'locked' : 'unlocked');
                setTouchedFranchiseLock(true);
              }}
              className="h-3.5 w-3.5 rounded-none accent-[#06C8C8]"
            />
            Lock
          </label>
        </div>
        <div className="relative">
          <button
            ref={franchiseTriggerRef}
            type="button"
            onClick={handleToggleFranchiseDropdown}
            className="flex w-full items-center justify-between rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 transition-colors hover:border-white/20 focus:border-[#06C8C8]/60"
          >
            <span
              className={`truncate ${
                !franchise || franchise === '__unchanged__'
                  ? 'text-slate-400'
                  : 'text-slate-100'
              }`}
            >
              {selectedFranchiseLabel}
            </span>
            <ChevronDown
              className={`ml-2 h-3.5 w-3.5 shrink-0 text-slate-400 transition-transform ${
                franchiseDropdownOpen ? 'rotate-180' : ''
              }`}
            />
          </button>

          <PortalDropdown
            anchorRef={franchiseTriggerRef}
            open={franchiseDropdownOpen}
            onClose={() => setFranchiseDropdownOpen(false)}
          >
            <CollectionPicker
              items={franchiseItems}
              placeholder="Search or create franchise..."
              selectedId={
                franchise && franchise !== '__unchanged__' ? franchise : null
              }
              showUnchanged={isBulk}
              unchangedLabel="Keep Unchanged (Mixed)"
              unchangedActive={franchise === '__unchanged__'}
              onSelectUnchanged={() => {
                setFranchise('__unchanged__');
                setTouchedFranchise(false);
                setFranchiseLock(franchiseLockInit);
                setTouchedFranchiseLock(false);
                setFranchiseDropdownOpen(false);
              }}
              showStandalone
              standaloneLabel="None"
              standaloneActive={franchise === ''}
              onSelectStandalone={() => handleSelectFranchise('')}
              onSelect={(id) => handleSelectFranchise(id)}
              onCreate={handleCreateFranchise}
              emptyLabel="No franchises yet"
              autoFocusSearch
              className="w-full"
              listClassName="max-h-[min(320px,40vh)]"
            />
          </PortalDropdown>
        </div>
      </div>

      <div className="grid grid-cols-2 gap-3">
        <label className="block">
          <span className="mb-1 block text-[11px] font-medium text-slate-400">
            Controller Support
          </span>
          <select
            value={controllerSupport}
            onChange={(e) => {
              setControllerSupport(e.target.value);
              setTouchedCtrl(true);
            }}
            className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
          >
            {isBulk && ctrlInitMixed && (
              <option value="__mixed__">— Mixed —</option>
            )}
            {(['controller', 'km_only'] as ControllerSupport[]).map((opt) => (
              <option key={opt} value={opt}>
                {CONTROLLER_LABELS[opt]}
              </option>
            ))}
          </select>
        </label>

        <label className="block">
          <span className="mb-1 block text-[11px] font-medium text-slate-400">
            Status
          </span>
          <select
            value={completionStatus}
            onChange={(e) => {
              setCompletionStatus(e.target.value);
              setTouchedStatus(true);
            }}
            className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
          >
            {isBulk && statusInitMixed && (
              <option value="__mixed__">— Mixed —</option>
            )}
            {(['unplayed', 'playing', 'completed'] as CompletionStatus[]).map((st) => (
              <option key={st} value={st}>
                {STATUS_LABELS[st]}
              </option>
            ))}
          </select>
        </label>
      </div>

      <div className="grid grid-cols-2 gap-3">
        <label className="block">
          <span className="mb-1 block text-[11px] font-medium text-slate-400">
            Generation
          </span>
          <select
            value={generationId}
            onChange={(e) => {
              setGenerationId(e.target.value);
              setTouchedGen(true);
            }}
            className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
          >
            {isBulk && genInitMixed && (
              <option value="__mixed__">— Mixed —</option>
            )}
            <option value="">
              {isBulk ? 'Auto (re-detect)' : `Auto (${autoDetectedGenLabel})`}
            </option>
            {generations.map((rule) => (
              <option key={rule.id} value={rule.id}>
                {rule.name}
              </option>
            ))}
          </select>
        </label>

        <label className="block">
          <span className="mb-1 block text-[11px] font-medium text-slate-400">
            Release Type
          </span>
          <select
            value={editionTag}
            onChange={(e) => {
              setEditionTag(e.target.value);
              setTouchedEdition(true);
            }}
            className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
          >
            {isBulk && editionInitMixed && (
              <option value="__mixed__">— Mixed —</option>
            )}
            <option value="">None</option>
            {(['remaster', 'remake'] as EditionTag[]).map((tag) => (
              <option key={tag} value={tag}>
                {EDITION_TAG_LABELS[tag]}
              </option>
            ))}
          </select>
        </label>
      </div>

      {/* Additional Generations (Issue #14) */}
      <div className="rounded-none border border-white/[0.06] bg-[#131722] px-3 py-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="text-[11px] font-medium text-slate-400">
            Additional Generations
          </span>
          <select
            value=""
            disabled={
              availableExtraGenerations.length === 0 ||
              (isBulk && extraGensInitMixed && !allowReplaceMixedExtraGens)
            }
            onChange={(e) => {
              handleAddExtraGeneration(e.target.value);
              e.target.value = '';
            }}
            className="rounded-none border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-45"
          >
            <option value="">+ Add Generation</option>
            {availableExtraGenerations.map((rule) => (
              <option key={rule.id} value={rule.id}>
                {rule.name}
              </option>
            ))}
          </select>
        </div>

        {visibleExtraGenIds.length > 0 && (
          <div className="mt-2 flex flex-wrap gap-1.5">
            {visibleExtraGenIds.map((genId) => {
              const rule = generations.find((r) => r.id === genId);
              const label = rule?.name ?? genId;
              return (
                <span
                  key={genId}
                  className="inline-flex items-center gap-1 rounded-none border border-[#06C8C8]/45 bg-[#06C8C8]/14 px-2 py-0.5 text-[11px] font-medium text-[#2DD4BF]"
                >
                  <span className="max-w-[180px] truncate">{label}</span>
                  <button
                    type="button"
                    onClick={() => handleRemoveExtraGeneration(genId)}
                    className="rounded-none p-0.5 hover:bg-[#06C8C8]/25 hover:text-white"
                    aria-label={`Remove ${label}`}
                  >
                    <X className="h-3 w-3" />
                  </button>
                </span>
              );
            })}
          </div>
        )}

        {isBulk && extraGensInitMixed && !allowReplaceMixedExtraGens && (
          <div className="mt-1.5 flex flex-wrap items-center justify-between gap-2">
            <p className="text-[11px] text-slate-500">
              Mixed across selected games — leave untouched to preserve existing values.
            </p>
            <button
              type="button"
              onClick={() => setAllowReplaceMixedExtraGens(true)}
              className="shrink-0 rounded-none border border-white/10 bg-[#1A202E] px-2 py-0.5 text-[10px] font-medium text-slate-300 hover:border-[#06C8C8]/50 hover:text-[#2DD4BF]"
            >
              Replace all
            </button>
          </div>
        )}
        {isBulk && extraGensInitMixed && allowReplaceMixedExtraGens && (
          <div className="mt-1.5 flex flex-wrap items-center justify-between gap-2">
            <p className="text-[11px] text-amber-300/90">
              Saving will replace additional generations on all selected games.
            </p>
            <button
              type="button"
              onClick={() => {
                setAllowReplaceMixedExtraGens(false);
                setTouchedExtraGens(false);
                setExtraGenerationIds([]);
              }}
              className="shrink-0 rounded-none border border-white/10 bg-[#1A202E] px-2 py-0.5 text-[10px] font-medium text-slate-300 hover:text-white"
            >
              Keep mixed
            </button>
          </div>
        )}
      </div>

      <label className="block">
        <span className="mb-1 block text-[11px] font-medium text-slate-400">
          Synopsis
        </span>
        <textarea
          rows={3}
          disabled={isBulk}
          value={isBulk ? '' : description}
          placeholder={isBulk ? 'Disabled when editing multiple games' : undefined}
          onChange={(e) => setDescription(e.target.value)}
          className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
        />
      </label>
    </div>
  );
}

interface CollectionTabProps {
  isBulk: boolean;
  collectionLock: TriLock;
  seriesLockInit: TriLock;
  collectionLockRef: RefObject<HTMLInputElement | null>;
  setCollectionLock: (val: TriLock) => void;
  setTouchedSeriesLock: (val: boolean) => void;
  setTouchedSeries: (val: boolean) => void;
  setPendingAppliedSeriesId: (val: string | null) => void;

  mainSeriesId: string;
  setMainSeriesId: (val: string) => void;
  mainTriggerRef: RefObject<HTMLButtonElement | null>;
  mainDropdownOpen: boolean;
  setMainDropdownOpen: (open: boolean) => void;
  handleToggleMainDropdown: () => void;
  selectedMainLabel: string;
  mainSeriesItems: CollectionPickerItem[];
  handleCreateMainSeries: (name: string) => void;

  subSeriesId: string;
  setSubSeriesId: (val: string) => void;
  canPickSub: boolean;
  subTriggerRef: RefObject<HTMLButtonElement | null>;
  subDropdownOpen: boolean;
  setSubDropdownOpen: (open: boolean) => void;
  handleToggleSubDropdown: () => void;
  selectedSubLabel: string;
  subSeriesItems: CollectionPickerItem[];
  handleCreateSubSeries: (name: string) => void;
}

export function CollectionTab({
  isBulk,
  collectionLock,
  seriesLockInit,
  collectionLockRef,
  setCollectionLock,
  setTouchedSeriesLock,
  setTouchedSeries,
  setPendingAppliedSeriesId,
  mainSeriesId,
  setMainSeriesId,
  mainTriggerRef,
  mainDropdownOpen,
  setMainDropdownOpen,
  handleToggleMainDropdown,
  selectedMainLabel,
  mainSeriesItems,
  handleCreateMainSeries,
  subSeriesId,
  setSubSeriesId,
  canPickSub,
  subTriggerRef,
  subDropdownOpen,
  setSubDropdownOpen,
  handleToggleSubDropdown,
  selectedSubLabel,
  subSeriesItems,
  handleCreateSubSeries,
}: CollectionTabProps) {
  return (
    <div className="space-y-3">
      <div className="rounded-none border border-white/[0.08] bg-[#131722] p-3">
        <div className="mb-2.5 flex items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-[12px] font-semibold text-slate-200">
            <Layers className="h-3.5 w-3.5 text-[#06C8C8]" />
            Collection Assignment
          </div>
          <label
            title="Lock collection (never override on metadata updates)"
            className="flex cursor-pointer items-center gap-1.5 text-[11px] font-medium text-slate-400 select-none hover:text-slate-200"
          >
            <input
              ref={collectionLockRef}
              type="checkbox"
              checked={collectionLock === 'locked'}
              onChange={(e) => {
                setCollectionLock(e.target.checked ? 'locked' : 'unlocked');
                setTouchedSeriesLock(true);
              }}
              className="h-3.5 w-3.5 rounded-none accent-[#06C8C8]"
            />
            Lock
          </label>
        </div>

        <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
          {/* Main Collection custom obsidian dropdown */}
          <div className="block">
            <span className="mb-1 block text-[11px] font-medium text-slate-400">
              Main Collection
            </span>
            <div className="relative">
              <button
                ref={mainTriggerRef}
                type="button"
                onClick={handleToggleMainDropdown}
                className="flex w-full items-center justify-between rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 transition-colors hover:border-white/20 focus:border-[#06C8C8]/60"
              >
                <span
                  className={`truncate ${
                    !mainSeriesId || mainSeriesId === '__unchanged__'
                      ? 'text-slate-400'
                      : 'text-slate-100'
                  }`}
                >
                  {selectedMainLabel}
                </span>
                <ChevronDown
                  className={`ml-2 h-3.5 w-3.5 shrink-0 text-slate-400 transition-transform ${
                    mainDropdownOpen ? 'rotate-180' : ''
                  }`}
                />
              </button>

              <PortalDropdown
                anchorRef={mainTriggerRef}
                open={mainDropdownOpen}
                onClose={() => setMainDropdownOpen(false)}
              >
                <CollectionPicker
                  items={mainSeriesItems}
                  placeholder="Search or create collection..."
                  selectedId={
                    mainSeriesId && mainSeriesId !== '__unchanged__'
                      ? mainSeriesId
                      : null
                  }
                  showUnchanged={isBulk}
                  unchangedLabel="Keep Unchanged (Mixed)"
                  unchangedActive={mainSeriesId === '__unchanged__'}
                  onSelectUnchanged={() => {
                    setMainSeriesId('__unchanged__');
                    setSubSeriesId('');
                    setPendingAppliedSeriesId(null);
                    setTouchedSeries(false);
                    setCollectionLock(seriesLockInit);
                    setTouchedSeriesLock(false);
                    setMainDropdownOpen(false);
                  }}
                  showStandalone
                  standaloneLabel="None / Standalone"
                  standaloneActive={mainSeriesId === ''}
                  onSelectStandalone={() => {
                    setMainSeriesId('');
                    setSubSeriesId('');
                    setPendingAppliedSeriesId(null);
                    setTouchedSeries(true);
                    setCollectionLock('locked');
                    setTouchedSeriesLock(true);
                    setMainDropdownOpen(false);
                  }}
                  onSelect={(id) => {
                    setMainSeriesId(id);
                    setSubSeriesId('');
                    setPendingAppliedSeriesId(null);
                    setTouchedSeries(true);
                    setCollectionLock('locked');
                    setTouchedSeriesLock(true);
                    setMainDropdownOpen(false);
                  }}
                  onCreate={handleCreateMainSeries}
                  emptyLabel="No collections yet"
                  autoFocusSearch
                  className="w-full"
                  listClassName="max-h-[min(320px,40vh)]"
                />
              </PortalDropdown>
            </div>
          </div>

          {/* Sub-Collection custom obsidian dropdown */}
          <div className="block">
            <span className="mb-1 block text-[11px] font-medium text-slate-400">
              Sub-Collection (Optional)
            </span>
            <div className="relative">
              <button
                ref={subTriggerRef}
                type="button"
                disabled={!canPickSub}
                onClick={handleToggleSubDropdown}
                className="flex w-full items-center justify-between rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 transition-colors hover:border-white/20 focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-45"
              >
                <span
                  className={`truncate ${
                    !subSeriesId ? 'text-slate-400' : 'text-slate-100'
                  }`}
                >
                  {selectedSubLabel}
                </span>
                <ChevronDown
                  className={`ml-2 h-3.5 w-3.5 shrink-0 text-slate-400 transition-transform ${
                    subDropdownOpen ? 'rotate-180' : ''
                  }`}
                />
              </button>

              <PortalDropdown
                anchorRef={subTriggerRef}
                open={subDropdownOpen && canPickSub}
                onClose={() => setSubDropdownOpen(false)}
              >
                <CollectionPicker
                  items={subSeriesItems}
                  placeholder="Search or create sub-collection..."
                  selectedId={subSeriesId || null}
                  showStandalone
                  standaloneLabel="None (place in Main Collection)"
                  standaloneActive={!subSeriesId}
                  onSelectStandalone={() => {
                    setSubSeriesId('');
                    setPendingAppliedSeriesId(null);
                    setTouchedSeries(true);
                    setCollectionLock('locked');
                    setTouchedSeriesLock(true);
                    setSubDropdownOpen(false);
                  }}
                  onSelect={(id) => {
                    setSubSeriesId(id);
                    setPendingAppliedSeriesId(null);
                    setTouchedSeries(true);
                    setCollectionLock('locked');
                    setTouchedSeriesLock(true);
                    setSubDropdownOpen(false);
                  }}
                  onCreate={handleCreateSubSeries}
                  emptyLabel="No sub-collections yet"
                  autoFocusSearch
                  className="w-full"
                  listClassName="max-h-[min(320px,40vh)]"
                />
              </PortalDropdown>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
