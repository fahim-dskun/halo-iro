import {PaletteSwatches} from './PaletteSwatches';
import {setPaletteColor,type PaletteProfile} from '../effectPalette';
import React, { useEffect, useRef, useState } from 'react';
import {
  ArrowUpRight,
  Bluetooth,
  ChevronDown,
  Layers,
  Lock,
  Monitor,
  Palette,
  Plus,
  Power,
  RotateCcw,
  SlidersHorizontal,
  Sun,
  Unlock,
} from 'lucide-react';
import { DeviceIcon, effectLabels, keyOf, label, type Props as Panel } from './DevicePanel';
import { AddLights } from './AddLights';
import type { NetworkLightTarget } from '../types';
import { type SceneProfile } from '../settings';
import { hex, rgb, updateLights, visibleLights, type RoomConfig, type Strip } from '../room';
import type { ChannelMapping, EffectKind } from '../types';
import type { BluetoothState } from './useBluetooth';
import { THEMES, type ThemeId } from '../themes';
import {
  isPresetPinned,
  partitionPresets,
  PRESET_CATALOG,
  type PinnedEntry,
} from '../presets';
import { DeletePresetDialog, MinimalPinIcon, PresetRow } from './PresetControls';
import './dashboard.css';
import {usePresetActions} from './PresetActions';

export type Page = 'home' | 'canvas' | 'calibration' | 'bluetooth' | 'hardware' | 'about';
type Props = {
  panel: Panel;
  lightingError: string | null;
  diagram: (d: ChannelMapping) => React.ReactNode;
  studio: (d: ChannelMapping) => void;
  room: RoomConfig;
  saveRoom: (room: RoomConfig, drag?: boolean) => void;
  bluetooth: BluetoothState;
  desktop: boolean;
  themeId: ThemeId;
  onTheme: (id: ThemeId) => void;
  on: boolean;
  toggle: () => void;
  brightness: number;
  dim: (v: number) => void;
  paletteProfile: PaletteProfile;
  editPalette: (profile:PaletteProfile)=>void;
  effect: EffectKind;
  change: (kind: EffectKind) => void;
  startup: boolean;
  setStartup: (enabled: boolean) => void;
  handoff: (enabled: boolean) => void;
  go: (page: Page) => void;
  pins: string[];
  deletedBuiltins: string[];
  selectedBuiltin: string | null;
  onPin: (name: string) => void;
  onUnpin: (name: string) => void;
  onDeletePreset: (name: string, source: 'builtin' | 'custom') => Promise<'ok' | 'blocked' | 'failed'>;
  onRestoreBuiltins: () => void;
  load: (name: string) => void;
  quick: (preset: SceneProfile) => void;
  save: (name: string) => Promise<boolean>;
  lights: {
    scanning: boolean;
    note: string | null;
    found: NetworkLightTarget[];
    saved: NetworkLightTarget[];
    scan: () => void;
    add: (light: NetworkLightTarget) => void;
    enable: (light: NetworkLightTarget) => void;
  };
};

function useSavedList(key: string, initial: string[]) {
  const [list, set] = useState<string[]>(() => {
    try {
      const data: unknown = JSON.parse(localStorage.getItem(key) ?? 'null');
      if (Array.isArray(data) && data.every((v) => typeof v === 'string')) return data;
    } catch {}
    return initial;
  });
  function toggle(id: string) {
    const next = list.includes(id) ? list.filter((v) => v !== id) : [...list, id];
    set(next);
    try {
      localStorage.setItem(key, JSON.stringify(next));
    } catch {}
  }
  return [list, toggle] as const;
}

function isBuiltinActive(profile: SceneProfile, p: Props, selectedBuiltin: string | null): boolean {
  const cfg = p.panel.config;
  if (cfg?.active_profile) return false;
  if (selectedBuiltin) {
    return selectedBuiltin.toLowerCase() === profile.name.toLowerCase() && p.effect === profile.effect.kind;
  }
  const sameKind = p.effect === profile.effect.kind || (p.effect === 'solid_color' && profile.effect.kind === 'solid_color');
  if (!sameKind) return false;
  if (profile.effect.kind !== 'solid_color') return true;
  const bMatch = cfg?.brightness === undefined || Math.abs(cfg.brightness - profile.brightness) < 0.04;
  const pMatch = !cfg?.primary_color || (cfg.primary_color.r === profile.primary_color.r && cfg.primary_color.g === profile.primary_color.g && cfg.primary_color.b === profile.primary_color.b);
  return bMatch && pMatch;
}

function PinnedPresetsCard({
  p,
  entries,
  selectedBuiltin,
  onApply,
  onUnpin,
}: {
  p: Props;
  entries: PinnedEntry[];
  selectedBuiltin: string | null;
  onApply: (entry: PinnedEntry) => void;
  onUnpin: (name: string) => void;
}) {
  return (
    <>
      {entries.length > 0 ? (
        <div className="pinned-grid" role="list" aria-label="Pinned Presets">
          {entries.map((entry) => {
            const active =
              entry.source === 'custom'
                ? p.panel.config?.active_profile === entry.profile.name
                : isBuiltinActive(entry.profile, p, selectedBuiltin);
            return (
              <PresetRow
                key={`pinned:${entry.source}:${entry.profile.name}`}
                profile={entry.profile}
                source={entry.source}
                active={Boolean(active)}
                pinned
                showDelete={false}
                onApply={() => onApply(entry)}
                onTogglePin={() => onUnpin(entry.profile.name)}
              />
            );
          })}
        </div>
      ) : (
        <p className="hi-note">
          No pinned presets. Pin any preset from Presets or Your Custom Presets below for one-click access.
        </p>
      )}
    </>
  );
}

function Presets({
  p,
  builtIn,
  custom,
  deletedBuiltins,
  selectedBuiltin,
  onApplyBuiltin,
  onPin,
  onDelete,
  onRestoreBuiltins,
}: {
  p: Props;
  builtIn: SceneProfile[];
  custom: SceneProfile[];
  deletedBuiltins: string[];
  selectedBuiltin: string | null;
  onApplyBuiltin: (profile: SceneProfile) => void;
  onPin: (name: string) => void;
  onDelete: (name: string, source: 'builtin' | 'custom') => void;
  onRestoreBuiltins: () => void;
}) {
  const [presetTab, setPresetTab] = useState<'built_in' | 'custom'>('built_in');
  const [name, setName] = useState('');
  const customModal = useRef<HTMLDialogElement>(null);
  const allCustom = p.panel.config?.profiles ?? [];
  const duplicate = allCustom.some((q) => q.name.toLowerCase() === name.trim().toLowerCase());

  function openAddCustom() {
    setName('');
    if (customModal.current && !customModal.current.open) {
      customModal.current.showModal();
    }
  }

  return (
    <>
      <div className="presets-bar">
        <div className="presets-tabs" role="tablist" aria-label="Preset collections">
          <button
            type="button"
            role="tab"
            className="presets-tab"
            aria-selected={presetTab === 'built_in'}
            onClick={() => setPresetTab('built_in')}
          >
            Presets ({builtIn.length})
          </button>
          <button
            type="button"
            role="tab"
            className="presets-tab"
            aria-selected={presetTab === 'custom'}
            onClick={() => setPresetTab('custom')}
          >
            Your Custom Presets ({custom.length})
          </button>
        </div>
        <div className="flex items-center gap-2">
          {deletedBuiltins.length > 0 && (
            <button
              type="button"
              className="hi-action"
              title="Restore deleted built-in presets"
              onClick={onRestoreBuiltins}
            >
              <RotateCcw size={14} />Restore
            </button>
          )}
          <button type="button" className="hi-action" onClick={openAddCustom}>
            <Plus size={14} />Add Custom Preset
          </button>
        </div>
      </div>

      {presetTab === 'built_in' ? (
        <div role="tabpanel" aria-label="Presets">
          {builtIn.length > 0 ? (
            <div className="tile-grid">
              {builtIn.map((q) => (
                <PresetRow
                  key={`builtin:${q.name}`}
                  profile={q}
                  source="builtin"
                  active={isBuiltinActive(q, p, selectedBuiltin)}
                  pinned={false}
                  onApply={() => onApplyBuiltin(q)}
                  onTogglePin={() => onPin(q.name)}
                  onDelete={() => onDelete(q.name, 'builtin')}
                />
              ))}
            </div>
          ) : (
            <p className="hi-note">
              All built-in presets are either pinned in Pinned Presets or removed.
            </p>
          )}
        </div>
      ) : (
        <div role="tabpanel" aria-label="Your Custom Presets">
          {custom.length > 0 ? (
            <div className="tile-grid">
              {custom.map((q) => (
                <PresetRow
                  key={`custom:${q.name}`}
                  profile={q}
                  source="custom"
                  active={p.panel.config?.active_profile === q.name}
                  pinned={false}
                  onApply={() => p.load(q.name)}
                  onTogglePin={() => onPin(q.name)}
                  onDelete={() => onDelete(q.name, 'custom')}
                />
              ))}
            </div>
          ) : (
            <div className="custom-presets-empty">
              <p className="hi-note">
                {allCustom.length > 0
                  ? 'All saved custom presets are currently pinned in Pinned Presets.'
                  : 'No custom presets saved yet. Save your active effect, colors, brightness, and speed for one-click reuse.'}
              </p>
              <button type="button" className="hi-action hi-primary" onClick={openAddCustom}>
                <Plus size={15} />Add Custom Preset
              </button>
            </div>
          )}
        </div>
      )}

      <dialog
        className="hi-dialog preset-dialog"
        ref={customModal}
        aria-labelledby="custom-preset-title"
        onCancel={(e) => {
          e.preventDefault();
          customModal.current?.close();
        }}
      >
        <h3 id="custom-preset-title" className="hi-subhead font-display">
          Add Custom Preset
        </h3>
        <p className="hi-note my-2">
          Saves current effect ({effectLabels[p.effect] ?? p.effect}), colors, brightness ({Math.round(p.brightness * 100)}%), and speed.
        </p>
        <form
          className="save-scene"
          onSubmit={async (e) => {
            e.preventDefault();
            if (await p.save(name.trim())) {
              setName('');
              setPresetTab('custom');
              customModal.current?.close();
            }
          }}
        >
          <label htmlFor="custom-preset-name">Preset name</label>
          <input
            id="custom-preset-name"
            autoFocus
            required
            placeholder="e.g. Evening Warmth"
            maxLength={60}
            value={name}
            onChange={(e) => setName(e.target.value)}
          />
          {duplicate && (
            <small className="hi-note">A custom preset with this name already exists and will be updated.</small>
          )}
          <div className="flex justify-end gap-2 mt-2">
            <button type="button" className="hi-action" onClick={() => customModal.current?.close()}>
              Cancel
            </button>
            <button type="submit" className="hi-action hi-primary" disabled={!name.trim() || p.panel.busy}>
              {duplicate ? 'Update Custom Preset' : 'Save Custom Preset'}
            </button>
          </div>
        </form>
      </dialog>
    </>
  );
}

export function lightingErrorFor(deviceId: string, lightingError: string | null) {
  if (!lightingError) return '';
  const prefix = deviceId + ':';
  if (!lightingError.startsWith(prefix)) return '';
  return lightingError.slice(prefix.length).trim() || lightingError;
}

function DeviceCard({ p, d }: { p: Props; d: ChannelMapping }) {
  const locked = !!d.locked;
  const fixed = (d.sync_mode ?? d.default_sync_mode) === 'static_only';
  const level = p.panel.config?.device_overrides?.[keyOf(d)]?.brightness_override ?? 1;
  const [value, setValue] = useState(level);
  useEffect(() => setValue(level), [level]);
  function commit() {
    if (!locked && level !== value) p.panel.override(d, { brightness_override: value });
  }
  return (
    <div className="dash-device" title={`${label(d)} · ${d.led_count} LEDs · ${d.bus}`}>
      <button className="device-open" onClick={() => p.studio(d)} title={'Open ' + label(d) + ' in Device Studio'}>
        <span className="flex items-center gap-2">
          <DeviceIcon device={d} />
          <span className="card-title truncate">{label(d)}</span>
          {locked && <Lock size={12} className="shrink-0 opacity-75" />}
          <ArrowUpRight size={14} className="ml-auto shrink-0" />
        </span>
        {p.diagram(d)}
      </button>
      {lightingErrorFor(d.device_id, p.lightingError) && <p role="alert" className="device-issue">{lightingErrorFor(d.device_id, p.lightingError)}</p>}
      <div className="device-adjust">
        <button
          className="sync-chip"
          aria-pressed={locked}
          title={locked ? 'Unlock device' : 'Lock device'}
          aria-label={locked ? 'Unlock ' + label(d) : 'Lock ' + label(d)}
          onClick={() => p.panel.lock(d, !locked)}
        >
          {locked ? <Lock size={12} /> : <Unlock size={12} />}
        </button>
        <button
          className="sync-chip"
          disabled={locked}
          title={locked ? 'Device locked' : fixed ? 'Static Only (click to switch to Live sync)' : 'Live sync (click to switch to Static Only)'}
          onClick={() => p.panel.mode(d, fixed ? 'full_dynamic' : 'static_only')}
        >
          {fixed ? 'Static' : 'Live'}
        </button>
        <input
          aria-label={label(d) + ' brightness'}
          disabled={locked}
          type="range"
          min={0}
          max={1}
          step={0.01}
          value={value}
          onChange={(e) => setValue(+e.target.value)}
          onPointerUp={commit}
          onKeyUp={commit}
          onBlur={commit}
          onPointerCancel={commit}
        />
        <output className="hover-stat">{Math.round(value * 100)}%</output>
      </div>
    </div>
  );
}

function BluetoothCards({ p }: { p: Props }) {
  const { room, bluetooth, saveRoom } = p;
  const links = bluetooth.status.links;
  const visible = visibleLights(room, links);
  const online = (s: Strip) => s.connect && links[s.address] === 'Connected';
  function open(id: string) {
    bluetooth.select(id);
    p.go('bluetooth');
  }
  function item(id: string, title: string, lights: Strip[], group = false) {
    const s = lights[0];
    if (!s) return null;
    const connected = lights.filter(online).length;
    const powered = lights.every((l) => l.power);
    const change = (patch: Partial<Strip>, drag = false) =>
      saveRoom(updateLights(room, lights.map((l) => l.address), patch), drag);
    const status = group
      ? connected + ' of ' + lights.length + ' connected'
      : s.connect
        ? links[s.address] ?? 'Connecting'
        : 'Disconnected';
    const Icon = group ? Layers : Bluetooth;
    return (
      <div key={id} className="home-light">
        <button className="light-label" onClick={() => open(id)}>
          <Icon size={16} />
          <span className="min-w-0">
            <span className="card-title block truncate">{title}</span>
            <small data-online={connected > 0}>{status}</small>
          </span>
          {!group && s.pinned && <MinimalPinIcon pinned size={12} />}
        </button>
        {lights.some((l) => !l.connect) && (
          <button className="hi-action" onClick={() => change({ connect: true })}>
            Connect
          </button>
        )}
        {s.protocol === 'auto' && !group ? (
          <button className="hi-action" onClick={() => open(id)}>
            Test light
          </button>
        ) : (
          <>
            <input
              type="color"
              aria-label={title + ' color'}
              title="Set a solid color and leave PC sync"
              value={hex(s.color)}
              onChange={(e) => change({ color: rgb(e.target.value), sync: false, effect: 'solid' }, true)}
            />
            <input
              type="range"
              min={0}
              max={1}
              step={0.01}
              value={s.brightness}
              aria-label={title + ' brightness'}
              onChange={(e) => change({ brightness: +e.target.value }, true)}
            />
            <button
              className="round-toggle"
              aria-pressed={powered}
              aria-label={title + ' power'}
              onClick={() => change({ power: !powered })}
            >
              <Power size={15} />
            </button>
          </>
        )}
      </div>
    );
  }
  return (
    <>
      {room.groups.map((g) => item('group/' + g.name, g.name, visible.filter((s) => g.members.includes(s.address)), true))}
      {visible.map((s) => item(s.address, s.name || s.address, [s]))}
      {!visible.length && <p className="hi-note">Connect a strip to control its color, brightness and power here.</p>}
      <button className="hi-action mt-3" onClick={() => open('')}>
        <Bluetooth size={14} />
        {visible.length ? 'Manage lights' : 'Find Bluetooth lights'}
        <ArrowUpRight size={14} />
      </button>
    </>
  );
}

export function Home(p: Props) {
  const [closed, toggle] = useSavedList('halo.home.collapsed', []);
  const actions=usePresetActions();
  const { pins, deletedBuiltins, selectedBuiltin } = p;
  const [pendingDelete, setPendingDelete] = useState<{ name: string; source: 'builtin' | 'custom' } | null>(null);
  const [deleteBlockedNote, setDeleteBlockedNote] = useState<string | null>(null);
  const deleteDialog = useRef<HTMLDialogElement>(null);
  const customProfiles = p.panel.config?.profiles ?? [];

  const { pinned, builtIn, custom } = partitionPresets(actions.catalog, customProfiles, pins, deletedBuiltins);

  function handlePin(name: string) {
    p.onPin(name);
    setDeleteBlockedNote(null);
  }

  function handleUnpin(name: string) {
    p.onUnpin(name);
    setDeleteBlockedNote(null);
  }

  function requestDelete(name: string, source: 'builtin' | 'custom') {
    if (isPresetPinned(pins, name)) {
      setDeleteBlockedNote(`“${name}” is pinned. Unpin it first before deleting.`);
      return;
    }
    setDeleteBlockedNote(null);
    setPendingDelete({ name, source });
    if (deleteDialog.current && !deleteDialog.current.open) {
      deleteDialog.current.showModal();
    }
  }

  async function confirmDelete() {
    if (!pendingDelete) return;
    const { name, source } = pendingDelete;
    const status = await p.onDeletePreset(name, source);
    if (status === 'blocked') {
      setDeleteBlockedNote(`“${name}” is pinned. Unpin it first before deleting.`);
    }
    setPendingDelete(null);
    deleteDialog.current?.close();
  }

  function handleRestoreBuiltins() {
    actions.restore();
  }

  function handleApplyBuiltin(profile: SceneProfile) {
    p.quick(profile);
  }

  function handleApplyPinned(entry: PinnedEntry) {
    if (entry.source === 'custom') {
      p.load(entry.profile.name);
    } else {
      handleApplyBuiltin(entry.profile);
    }
  }

  const devices = p.panel.devices.filter((d) => d.enabled);
  const connected = p.room.strips.filter((s) => s.connect && !s.hidden && p.bluetooth.status.links[s.address] === 'Connected').length;

  function section(id: string, title: string, Icon: React.ComponentType<{ size?: string | number }>, body: React.ReactNode, note?: string, grow = false, action?: React.ReactNode) {
    const expanded = !closed.includes(id);
    return (
      <section className={'dash-section frosted-panel dash-' + id + (grow && expanded ? ' dash-grow' : '')} key={id} title={note}>
        <h2 className="dash-title-row">
          <button className="dash-heading" aria-controls={'dash-' + id} aria-expanded={expanded} onClick={() => toggle(id)}>
            <Icon size={20} />
            {title}
            {note && <small className="dash-note-hover">{note}</small>}
            <ChevronDown size={16} />
          </button>
          {action}
        </h2>
        <div className="dash-reveal" id={'dash-' + id} aria-hidden={!expanded}>
          <div>
            <div className="dash-body">{body}</div>
          </div>
        </div>
      </section>
    );
  }

  const config = p.panel.config;
  return (
    <div className="dashboard">
      <div className="dash-column">
        {section(
          'devices',
          'Devices',
          Monitor,
          devices.length ? (
            <div className="devices-grid">
              {devices.map((d) => (
                <DeviceCard key={keyOf(d)} d={d} p={p} />
              ))}
            </div>
          ) : (
            <p className="hi-note">No devices are visible yet.</p>
          ),
          devices.length + ' visible',
          true,
          <AddLights
            desktop={p.desktop}
            busy={p.panel.busy}
            scanning={p.lights.scanning}
            note={p.lights.note}
            found={p.lights.found}
            saved={p.lights.saved}
            onScan={p.lights.scan}
            onAdd={p.lights.add}
            onEnable={p.lights.enable}
          />,
        )}
        {section(
          'presets',
          'Your Presets',
          Palette,
          <Presets
            p={p}
            builtIn={builtIn}
            custom={custom}
            deletedBuiltins={deletedBuiltins}
            selectedBuiltin={selectedBuiltin}
            onApplyBuiltin={handleApplyBuiltin}
            onPin={handlePin}
            onDelete={requestDelete}
            onRestoreBuiltins={handleRestoreBuiltins}
          />,
          undefined,
          true,
        )}
        {section('bluetooth', 'Bluetooth', Bluetooth, <BluetoothCards p={p} />, connected + ' connected')}
      </div>
      <div className="dash-column">
        {section(
          'pinned',
          'Pinned Presets',
          () => <MinimalPinIcon pinned size={18} />,
          <>
            {deleteBlockedNote && (
              <p role="status" className="hi-note mb-2">
                {deleteBlockedNote}
              </p>
            )}
            <PinnedPresetsCard
              p={p}
              entries={pinned}
              selectedBuiltin={selectedBuiltin}
              onApply={handleApplyPinned}
              onUnpin={handleUnpin}
            />
          </>,
          pinned.length + ' pinned',
        )}
        {section(
          'settings',
          'Quick Controls',
          SlidersHorizontal,
          <div className="quick-controls">
            <label>
              Master lights
              <button className="hi-power" aria-pressed={p.on} onClick={p.toggle}>
                <span />
                {p.on ? 'On' : 'Off'}
              </button>
            </label>
            <label>
              Global brightness<output>{Math.round(p.brightness * 100)}%</output>
              <input
                type="range"
                min={0.05}
                max={1}
                step={0.01}
                value={p.brightness}
                onChange={(e) => p.dim(+e.target.value)}
              />
            </label>
            <label className="quick-row-inline">
              <span>Active effect</span>
              <select aria-label="Active effect" value={p.effect} onChange={(e) => { p.change(e.target.value as EffectKind); }}>
                {Object.entries(effectLabels).map(([id, text]) => (
                  <option key={id} value={id}>
                    {text}
                  </option>
                ))}
              </select>
            </label>
            <PaletteSwatches profile={p.paletteProfile} change={(i,color)=>p.editPalette(setPaletteColor(p.paletteProfile,i,color))}/>
            <details className="placement mt-2">
              <summary>Behavior &amp; startup</summary>
              <div className="quick-controls pt-2">
                <label title="Keep supported hardware animating when exiting to tray">
                  Keep animating on quit
                  <input
                    type="checkbox"
                    checked={config?.keep_hardware_animating_on_quit ?? true}
                    disabled={!p.desktop || !config || p.panel.busy}
                    onChange={(e) => p.handoff(e.target.checked)}
                  />
                </label>
                <label title="Launch minimized at sign-in">
                  Start with Windows
                  <input
                    type="checkbox"
                    checked={p.startup}
                    disabled={!p.desktop}
                    onChange={(e) => p.setStartup(e.target.checked)}
                  />
                </label>
                <label className="quick-row-inline">
                  <span>Theme</span>
                  <select aria-label="Theme" value={p.themeId} onChange={(e) => p.onTheme(e.target.value as ThemeId)}>
                    {THEMES.map((t) => (
                      <option key={t.id} value={t.id}>
                        {t.name}
                      </option>
                    ))}
                  </select>
                </label>
              </div>
            </details>
          </div>,
          undefined,
          true,
        )}
      </div>
      <DeletePresetDialog
        dialogRef={deleteDialog}
        pending={pendingDelete}
        busy={p.panel.busy}
        onCancel={() => {
          setPendingDelete(null);
          deleteDialog.current?.close();
        }}
        onConfirm={() => void confirmDelete()}
      />
    </div>
  );
}
