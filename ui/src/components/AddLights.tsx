import React, { useRef, useState } from 'react';
import { Plus } from 'lucide-react';
import type { NetworkLightProtocol, NetworkLightTarget } from '../types';

const protocols: { id: NetworkLightProtocol; label: string; leds: number }[] = [
  { id: 'yeelight', label: 'Yeelight', leds: 1 },
  { id: 'philips_wiz', label: 'Philips Wiz', leds: 1 },
  { id: 'govee', label: 'Govee', leds: 1 },
  { id: 'lifx', label: 'LIFX', leds: 1 },
  { id: 'elgato_light', label: 'Elgato', leds: 1 },
  { id: 'kasa_smart', label: 'TP-Link Kasa', leds: 1 },
  { id: 'philips_hue', label: 'Philips Hue', leds: 1 },
  { id: 'nanoleaf', label: 'Nanoleaf', leds: 12 },
  { id: 'wled_drgb', label: 'WLED', leds: 30 },
  { id: 'wled_warls', label: 'WLED WARLS', leds: 30 },
  { id: 'ddp', label: 'DDP', leds: 30 },
  { id: 'e131_sacn', label: 'sACN', leds: 30 },
];

function protocolLabel(protocol: NetworkLightProtocol) {
  return protocols.find((item) => item.id === protocol)?.label ?? protocol;
}

function sameLight(a: NetworkLightTarget, b: NetworkLightTarget) {
  return a.protocol === b.protocol && a.host === b.host;
}

export function AddLights({
  desktop,
  busy,
  scanning,
  note,
  found,
  saved,
  onScan,
  onAdd,
  onEnable,
}: {
  desktop: boolean;
  busy: boolean;
  scanning: boolean;
  note: string | null;
  found: NetworkLightTarget[];
  saved: NetworkLightTarget[];
  onScan: () => void;
  onAdd: (light: NetworkLightTarget) => void;
  onEnable: (light: NetworkLightTarget) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [host, setHost] = useState('');
  const [protocol, setProtocol] = useState<NetworkLightProtocol>('yeelight');
  const pending = found.filter((light) => {
    const existing = saved.find((item) => sameLight(item, light));
    return !existing || !existing.enabled;
  });
  const offline = saved.filter((light) => !light.enabled && !found.some((item) => sameLight(item, light)));

  function open() {
    dialog.current?.showModal();
    if (desktop) onScan();
  }

  function addManual() {
    const ip = host.trim();
    if (!ip) return;
    const spec = protocols.find((item) => item.id === protocol);
    onAdd({
      id: `${protocol}-${ip.replace(/\./g, '-')}`,
      name: `${spec?.label ?? 'Light'} (${ip})`,
      protocol,
      host: ip,
      led_count: spec?.leds ?? 1,
      universe: 1,
      token: null,
      enabled: true,
    });
    setHost('');
  }

  return (
    <>
      <button type="button" className="dash-add-light" onClick={open}>
        <Plus size={15} strokeWidth={1.75} />
        Add light
      </button>
      <dialog ref={dialog} className="hi-dialog add-light-dialog" aria-labelledby="add-light-title">
        <div className="add-light-head">
          <h2 id="add-light-title">Add light</h2>
          <button type="button" className="hi-action" onClick={() => dialog.current?.close()}>Close</button>
        </div>
        {!desktop && <p className="hi-note">Light scanning is available in the Windows app.</p>}
        {desktop && (
          <div className="add-light-row">
            <span className="hi-note">{scanning ? 'Looking for lights…' : note ?? 'Scan finds lights on this network.'}</span>
            <button type="button" className="hi-action" disabled={busy || scanning} onClick={onScan}>
              {scanning ? 'Scanning…' : 'Scan'}
            </button>
          </div>
        )}
        {pending.map((light) => {
          const existing = saved.find((item) => sameLight(item, light));
          return (
            <div key={`${light.protocol}-${light.host}`} className="add-light-row">
              <span>
                <strong>{light.name}</strong>
                <small>{protocolLabel(light.protocol)} · {light.host}</small>
              </span>
              <button
                type="button"
                className="hi-action hi-primary"
                disabled={busy}
                onClick={() => (existing ? onEnable(existing) : onAdd(light))}
              >
                {existing ? 'Turn on' : 'Add'}
              </button>
            </div>
          );
        })}
        {offline.map((light) => (
          <div key={light.id} className="add-light-row">
            <span>
              <strong>{light.name}</strong>
              <small>{protocolLabel(light.protocol)} · {light.host} · off</small>
            </span>
            <button type="button" className="hi-action" disabled={busy} onClick={() => onEnable(light)}>
              Turn on
            </button>
          </div>
        ))}
        <form
          className="add-light-manual"
          onSubmit={(e) => {
            e.preventDefault();
            addManual();
          }}
        >
          <input
            type="text"
            placeholder="IP address"
            value={host}
            onChange={(e) => setHost(e.target.value)}
            aria-label="Light IP address"
          />
          <select
            value={protocol}
            onChange={(e) => setProtocol(e.target.value as NetworkLightProtocol)}
            aria-label="Light type"
          >
            {protocols.map((item) => (
              <option key={item.id} value={item.id}>{item.label}</option>
            ))}
          </select>
          <button type="submit" className="hi-action hi-primary" disabled={busy || !host.trim()}>
            Add
          </button>
        </form>
      </dialog>
    </>
  );
}
