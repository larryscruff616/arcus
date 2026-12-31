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
export type DropdownKey = 'franchise' | 'main' | 'sub';

const INPUT_CLS =
  'w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50';

function TextField({
  label,
  value,
  disabled,
  type = 'text',
  placeholder,
  onChange,
  onBlur,
}: {
  label: string;
  value: string;
  disabled?: boolean;
  type?: 'text' | 'date';
  placeholder?: string;
  onChange: (val: string) => void;
  onBlur?: () => void;
}) {
  return (
    <label className="block">
      <span className="mb-1 block text-[11px] font-medium text-slate-400">{label}</span>
      <input
        type={type}
        disabled={disabled}
        value={value}
        placeholder={placeholder}
        onChange={(e) => onChange(e.target.value)}
        onBlur={onBlur}
        className={INPUT_CLS}
      />
    </label>
  );
}

function SelectField({
  label,
  value,
  showMixed,
  onChange,
  options,
}: {
  label: string;
  value: string;
  showMixed: boolean;
  onChange: (val: string) => void;
  options: { value: string; label: string }[];
}) {
  return (
    <label className="block">
      <span className="mb-1 block text-[11px] font-medium text-slate-400">{label}</span>
      <select value={value} onChange={(e) => onChange(e.target.value)} className={INPUT_CLS}>
        {showMixed && <option value="__mixed__">— Mixed —</option>}
        {options.map((opt) => (
          <option key={opt.value} value={opt.value}>
            {opt.label}
          </option>
        ))}
      </select>
    </label>
  );
}

function LockCheckbox({
  inputRef,
  lock,
  title,
  onChange,
}: {
  inputRef: RefObject<HTMLInputElement | null>;
  lock: TriLock;
  title: string;
  onChange: (next: TriLock) => void;
}) {
  return (
    <label
      title={title}
      className="flex cursor-pointer items-center gap-1.5 text-[11px] font-medium text-slate-400 select-none hover:text-slate-200"
    >
      <input
        ref={inputRef}
        type="checkbox"
        checked={lock === 'locked'}
        onChange={(e) => onChange(e.target.checked ? 'locked' : 'unlocked')}
        className="h-3.5 w-3.5 rounded-none accent-[#06C8C8]"
      />
      Lock
    </label>
  );
}

function PickerDropdownField({
  triggerRef,
  open,
  disabled,
  labelText,
  muted,
  onToggle,
  onClose,
  items,
  placeholder,
  selectedId,
  showUnchanged,
  unchangedActive,
  onSelectUnchanged,
  standaloneLabel,
  standaloneActive,
  onSelectStandalone,
  onSelect,
  onCreate,
  emptyLabel,
}: {
  triggerRef: RefObject<HTMLButtonElement | null>;
  open: boolean;
  disabled?: boolean;
  labelText: string;
  muted: boolean;
  onToggle: () => void;
  onClose: () => void;
  items: CollectionPickerItem[];
  placeholder: string;
  selectedId: string | null;
  showUnchanged?: boolean;
  unchangedActive?: boolean;
  onSelectUnchanged?: () => void;
  standaloneLabel: string;
  standaloneActive: boolean;
  onSelectStandalone: () => void;
  onSelect: (id: string) => void;
  onCreate: (name: string) => void;
  emptyLabel: string;
}) {
  return (
    <div className="relative">
      <button
        ref={triggerRef}
        type="button"
        disabled={disabled}
        onClick={onToggle}
        className="flex w-full items-center justify-between rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 transition-colors hover:border-white/20 focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-45"
      >
        <span className={`truncate ${muted ? 'text-slate-400' : 'text-slate-100'}`}>
          {labelText}
        </span>
        <ChevronDown
          className={`ml-2 h-3.5 w-3.5 shrink-0 text-slate-400 transition-transform ${open ? 'rotate-180' : ''}`}
        />
      </button>
      <PortalDropdown anchorRef={triggerRef} open={open && !disabled} onClose={onClose}>
        <CollectionPicker
          items={items}
          placeholder={placeholder}
          selectedId={selectedId}
          showUnchanged={showUnchanged}
          unchangedLabel="Keep Unchanged (Mixed)"
          unchangedActive={unchangedActive}
          onSelectUnchanged={onSelectUnchanged}
          showStandalone
          standaloneLabel={standaloneLabel}
          standaloneActive={standaloneActive}
          onSelectStandalone={onSelectStandalone}
          onSelect={onSelect}
          onCreate={onCreate}
          emptyLabel={emptyLabel}
          autoFocusSearch
          className="w-full"
          listClassName="max-h-[min(320px,40vh)]"
        />
      </PortalDropdown>
    </div>
  );
}

interface DetailsTabProps {
  isBulk: boolean;
  singleGame: Game | undefined;
  onOpenMetaSearch: () => void;
  isTouched: (key: string) => boolean;
  markTouched: (key: string, on?: boolean) => void;
  initials: { title: string; sortTitle: string; dev: string; pub: string };
  bulkMixed: {
    dev: boolean;
    pub: boolean;
    ctrl: boolean;
    status: boolean;
    gen: boolean;
    edition: boolean;
    extraGens: boolean;
  };
  title: string;
  setTitle: (val: string) => void;
  sortTitle: string;
  setSortTitle: (val: string) => void;
  releaseDate: string;
  setReleaseDate: (val: string) => void;
  developer: string;
  setDeveloper: (val: string) => void;
  publisher: string;
  setPublisher: (val: string) => void;
  franchise: string;
  setFranchise: (val: string) => void;
  franchiseLock: TriLock;
  setFranchiseLock: (val: TriLock) => void;
  franchiseLockInit: TriLock;
  franchiseLockRef: RefObject<HTMLInputElement | null>;
  franchiseTriggerRef: RefObject<HTMLButtonElement | null>;
  openDropdown: DropdownKey | null;
  toggleDropdown: (key: DropdownKey) => void;
  closeDropdowns: () => void;
  selectedFranchiseLabel: string;
  franchiseItems: CollectionPickerItem[];
  onSelectFranchise: (name: string) => void;
  onCreateFranchise: (rawName: string) => void;
  controllerSupport: string;
  setControllerSupport: (val: string) => void;
  completionStatus: string;
  setCompletionStatus: (val: string) => void;
  generationId: string;
  setGenerationId: (val: string) => void;
  autoDetectedGenLabel: string;
  generations: GenerationRule[];
  editionTag: string;
  setEditionTag: (val: string) => void;
  allowReplaceMixedExtraGens: boolean;
  setAllowReplaceMixedExtraGens: (val: boolean) => void;
  setExtraGenerationIds: (val: string[]) => void;
  visibleExtraGenIds: string[];
  availableExtraGenerations: GenerationRule[];
  onAddExtraGeneration: (genId: string) => void;
  onRemoveExtraGeneration: (genId: string) => void;
  description: string;
  setDescription: (val: string) => void;
}

export function DetailsTab(p: DetailsTabProps) {
  const { isBulk, isTouched, markTouched, initials, bulkMixed } = p;
  const smartBlur = (val: string, initial: string, key: string, setter: (v: string) => void) => () => {
    if (isTouched(key) && val.trim() !== initial.trim()) setter(toSmartTitleCase(val));
  };

  return (
    <div className="space-y-3">
      {!isBulk && p.singleGame && (
        <div className="flex justify-end">
          <button
            type="button"
            onClick={p.onOpenMetaSearch}
            className="flex items-center gap-1.5 rounded-none border border-white/10 bg-[#1A202E] px-2.5 py-1 text-[12px] font-medium text-[#2DD4BF] hover:border-[#06C8C8]/50"
          >
            <Search className="h-3.5 w-3.5" />
            Search Metadata
          </button>
        </div>
      )}

      <TextField
        label="Title"
        disabled={isBulk}
        value={isBulk ? '' : p.title}
        placeholder={isBulk ? 'Disabled when editing multiple games' : undefined}
        onChange={(v) => {
          p.setTitle(v);
          markTouched('title');
        }}
        onBlur={isBulk ? undefined : smartBlur(p.title, initials.title, 'title', p.setTitle)}
      />

      <div className="grid grid-cols-2 gap-3">
        <TextField
          label="Sort Title"
          disabled={isBulk}
          value={isBulk ? '' : p.sortTitle}
          placeholder={isBulk ? 'Disabled when editing multiple games' : undefined}
          onChange={(v) => {
            p.setSortTitle(v);
            markTouched('sortTitle');
          }}
          onBlur={isBulk ? undefined : smartBlur(p.sortTitle, initials.sortTitle, 'sortTitle', p.setSortTitle)}
        />
        <TextField
          label="Release Date"
          type={isBulk ? 'text' : 'date'}
          disabled={isBulk}
          value={isBulk ? '' : p.releaseDate}
          placeholder={isBulk ? 'Disabled when editing multiple games' : undefined}
          onChange={(v) => {
            p.setReleaseDate(v);
            markTouched('releaseDate');
          }}
        />
      </div>

      <div className="grid grid-cols-2 gap-3">
        <TextField
          label="Developer"
          value={p.developer}
          placeholder={isBulk && bulkMixed.dev ? '— Mixed —' : undefined}
          onChange={(v) => {
            p.setDeveloper(v);
            markTouched('dev');
          }}
          onBlur={smartBlur(p.developer, initials.dev, 'dev', p.setDeveloper)}
        />
        <TextField
          label="Publisher"
          value={p.publisher}
          placeholder={isBulk && bulkMixed.pub ? '— Mixed —' : undefined}
          onChange={(v) => {
            p.setPublisher(v);
            markTouched('pub');
          }}
          onBlur={smartBlur(p.publisher, initials.pub, 'pub', p.setPublisher)}
        />
      </div>

      <div className="block">
        <div className="mb-1 flex items-center justify-between gap-2">
          <span className="text-[11px] font-medium text-slate-400">Franchise</span>
          <LockCheckbox
            inputRef={p.franchiseLockRef}
            lock={p.franchiseLock}
            title="Never override Franchise on metadata updates"
            onChange={(next) => {
              p.setFranchiseLock(next);
              markTouched('franchiseLock');
            }}
          />
        </div>
        <PickerDropdownField
          triggerRef={p.franchiseTriggerRef}
          open={p.openDropdown === 'franchise'}
          labelText={p.selectedFranchiseLabel}
          muted={!p.franchise || p.franchise === '__unchanged__'}
          onToggle={() => p.toggleDropdown('franchise')}
          onClose={p.closeDropdowns}
          items={p.franchiseItems}
          placeholder="Search or create franchise..."
          selectedId={p.franchise && p.franchise !== '__unchanged__' ? p.franchise : null}
          showUnchanged={isBulk}
          unchangedActive={p.franchise === '__unchanged__'}
          onSelectUnchanged={() => {
            p.setFranchise('__unchanged__');
            markTouched('franchise', false);
            p.setFranchiseLock(p.franchiseLockInit);
            markTouched('franchiseLock', false);
            p.closeDropdowns();
          }}
          standaloneLabel="None"
          standaloneActive={p.franchise === ''}
          onSelectStandalone={() => p.onSelectFranchise('')}
          onSelect={p.onSelectFranchise}
          onCreate={p.onCreateFranchise}
          emptyLabel="No franchises yet"
        />
      </div>

      <div className="grid grid-cols-2 gap-3">
        <SelectField
          label="Controller Support"
          value={p.controllerSupport}
          showMixed={isBulk && bulkMixed.ctrl}
          onChange={(v) => {
            p.setControllerSupport(v);
            markTouched('ctrl');
          }}
          options={(['controller', 'km_only'] as ControllerSupport[]).map((o) => ({
            value: o,
            label: CONTROLLER_LABELS[o],
          }))}
        />
        <SelectField
          label="Status"
          value={p.completionStatus}
          showMixed={isBulk && bulkMixed.status}
          onChange={(v) => {
            p.setCompletionStatus(v);
            markTouched('status');
          }}
          options={(['unplayed', 'playing', 'completed'] as CompletionStatus[]).map((s) => ({
            value: s,
            label: STATUS_LABELS[s],
          }))}
        />
      </div>

      <div className="grid grid-cols-2 gap-3">
        <SelectField
          label="Generation"
          value={p.generationId}
          showMixed={isBulk && bulkMixed.gen}
          onChange={(v) => {
            p.setGenerationId(v);
            markTouched('gen');
          }}
          options={[
            { value: '', label: isBulk ? 'Auto (re-detect)' : `Auto (${p.autoDetectedGenLabel})` },
            ...p.generations.map((r) => ({ value: r.id, label: r.name })),
          ]}
        />
        <SelectField
          label="Release Type"
          value={p.editionTag}
          showMixed={isBulk && bulkMixed.edition}
          onChange={(v) => {
            p.setEditionTag(v);
            markTouched('edition');
          }}
          options={[
            { value: '', label: 'None' },
            ...(['remaster', 'remake'] as EditionTag[]).map((t) => ({
              value: t,
              label: EDITION_TAG_LABELS[t],
            })),
          ]}
        />
      </div>

      <div className="rounded-none border border-white/[0.06] bg-[#131722] px-3 py-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="text-[11px] font-medium text-slate-400">Additional Generations</span>
          <select
            value=""
            disabled={
              p.availableExtraGenerations.length === 0 ||
              (isBulk && bulkMixed.extraGens && !p.allowReplaceMixedExtraGens)
            }
            onChange={(e) => {
              p.onAddExtraGeneration(e.target.value);
              e.target.value = '';
            }}
            className="rounded-none border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-45"
          >
            <option value="">+ Add Generation</option>
            {p.availableExtraGenerations.map((r) => (
              <option key={r.id} value={r.id}>
                {r.name}
              </option>
            ))}
          </select>
        </div>

        {p.visibleExtraGenIds.length > 0 && (
          <div className="mt-2 flex flex-wrap gap-1.5">
            {p.visibleExtraGenIds.map((genId) => {
              const label = p.generations.find((r) => r.id === genId)?.name ?? genId;
              return (
                <span
                  key={genId}
                  className="inline-flex items-center gap-1 rounded-none border border-[#06C8C8]/45 bg-[#06C8C8]/14 px-2 py-0.5 text-[11px] font-medium text-[#2DD4BF]"
                >
                  <span className="max-w-[180px] truncate">{label}</span>
                  <button
                    type="button"
                    onClick={() => p.onRemoveExtraGeneration(genId)}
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

        {isBulk && bulkMixed.extraGens && (
          <div className="mt-1.5 flex flex-wrap items-center justify-between gap-2">
            <p className={`text-[11px] ${p.allowReplaceMixedExtraGens ? 'text-amber-300/90' : 'text-slate-500'}`}>
              {p.allowReplaceMixedExtraGens
                ? 'Saving will replace additional generations on all selected games.'
                : 'Mixed across selected games — leave untouched to preserve existing values.'}
            </p>
            <button
              type="button"
              onClick={() => {
                if (p.allowReplaceMixedExtraGens) {
                  p.setAllowReplaceMixedExtraGens(false);
                  markTouched('extraGens', false);
                  p.setExtraGenerationIds([]);
                } else {
                  p.setAllowReplaceMixedExtraGens(true);
                }
              }}
              className="shrink-0 rounded-none border border-white/10 bg-[#1A202E] px-2 py-0.5 text-[10px] font-medium text-slate-300 hover:border-[#06C8C8]/50 hover:text-white"
            >
              {p.allowReplaceMixedExtraGens ? 'Keep mixed' : 'Replace all'}
            </button>
          </div>
        )}
      </div>

      <label className="block">
        <span className="mb-1 block text-[11px] font-medium text-slate-400">Synopsis</span>
        <textarea
          rows={3}
          disabled={isBulk}
          value={isBulk ? '' : p.description}
          placeholder={isBulk ? 'Disabled when editing multiple games' : undefined}
          onChange={(e) => p.setDescription(e.target.value)}
          className={INPUT_CLS}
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
  markTouched: (key: string, on?: boolean) => void;
  setPendingAppliedSeriesId: (val: string | null) => void;
  mainSeriesId: string;
  setMainSeriesId: (val: string) => void;
  mainTriggerRef: RefObject<HTMLButtonElement | null>;
  selectedMainLabel: string;
  mainSeriesItems: CollectionPickerItem[];
  onCreateMainSeries: (name: string) => void;
  subSeriesId: string;
  setSubSeriesId: (val: string) => void;
  canPickSub: boolean;
  subTriggerRef: RefObject<HTMLButtonElement | null>;
  selectedSubLabel: string;
  subSeriesItems: CollectionPickerItem[];
  onCreateSubSeries: (name: string) => void;
  openDropdown: DropdownKey | null;
  toggleDropdown: (key: DropdownKey) => void;
  closeDropdowns: () => void;
}

export function CollectionTab(p: CollectionTabProps) {
  const applySeriesChange = (nextMain: string | null, nextSub: string) => {
    if (nextMain !== null) p.setMainSeriesId(nextMain);
    p.setSubSeriesId(nextSub);
    p.setPendingAppliedSeriesId(null);
    p.markTouched('series');
    p.setCollectionLock('locked');
    p.markTouched('seriesLock');
    p.closeDropdowns();
  };

  return (
    <div className="space-y-3">
      <div className="rounded-none border border-white/[0.08] bg-[#131722] p-3">
        <div className="mb-2.5 flex items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-[12px] font-semibold text-slate-200">
            <Layers className="h-3.5 w-3.5 text-[#06C8C8]" />
            Collection Assignment
          </div>
          <LockCheckbox
            inputRef={p.collectionLockRef}
            lock={p.collectionLock}
            title="Lock collection (never override on metadata updates)"
            onChange={(next) => {
              p.setCollectionLock(next);
              p.markTouched('seriesLock');
            }}
          />
        </div>

        <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
          <div className="block">
            <span className="mb-1 block text-[11px] font-medium text-slate-400">
              Main Collection
            </span>
            <PickerDropdownField
              triggerRef={p.mainTriggerRef}
              open={p.openDropdown === 'main'}
              labelText={p.selectedMainLabel}
              muted={!p.mainSeriesId || p.mainSeriesId === '__unchanged__'}
              onToggle={() => p.toggleDropdown('main')}
              onClose={p.closeDropdowns}
              items={p.mainSeriesItems}
              placeholder="Search or create collection..."
              selectedId={p.mainSeriesId && p.mainSeriesId !== '__unchanged__' ? p.mainSeriesId : null}
              showUnchanged={p.isBulk}
              unchangedActive={p.mainSeriesId === '__unchanged__'}
              onSelectUnchanged={() => {
                p.setMainSeriesId('__unchanged__');
                p.setSubSeriesId('');
                p.setPendingAppliedSeriesId(null);
                p.markTouched('series', false);
                p.setCollectionLock(p.seriesLockInit);
                p.markTouched('seriesLock', false);
                p.closeDropdowns();
              }}
              standaloneLabel="None / Standalone"
              standaloneActive={p.mainSeriesId === ''}
              onSelectStandalone={() => applySeriesChange('', '')}
              onSelect={(id) => applySeriesChange(id, '')}
              onCreate={p.onCreateMainSeries}
              emptyLabel="No collections yet"
            />
          </div>

          <div className="block">
            <span className="mb-1 block text-[11px] font-medium text-slate-400">
              Sub-Collection (Optional)
            </span>
            <PickerDropdownField
              triggerRef={p.subTriggerRef}
              open={p.openDropdown === 'sub'}
              disabled={!p.canPickSub}
              labelText={p.selectedSubLabel}
              muted={!p.subSeriesId}
              onToggle={() => {
                if (p.canPickSub) p.toggleDropdown('sub');
              }}
              onClose={p.closeDropdowns}
              items={p.subSeriesItems}
              placeholder="Search or create sub-collection..."
              selectedId={p.subSeriesId || null}
              standaloneLabel="None (place in Main Collection)"
              standaloneActive={!p.subSeriesId}
              onSelectStandalone={() => applySeriesChange(null, '')}
              onSelect={(id) => applySeriesChange(null, id)}
              onCreate={p.onCreateSubSeries}
              emptyLabel="No sub-collections yet"
            />
          </div>
        </div>
      </div>
    </div>
  );
}
