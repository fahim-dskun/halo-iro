import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Download } from 'lucide-react';
import type { HaloConfig } from '../settings';

type Result = { status: string; available?: boolean };
type Props = {
  config: HaloConfig;
  busy: boolean;
  persist: (command: string, args: Record<string, unknown>) => Promise<boolean>;
};

export function UpdateSettings({ config, busy, persist }: Props) {
  const [checking, setChecking] = useState(false);
  const [result, setResult] = useState<Result>({ status: '' });
  async function check(install: boolean) {
    setChecking(true);
    setResult({ status: install ? 'Downloading and checking the update...' : 'Checking GitHub Releases...' });
    try {
      setResult(await invoke<Result>('check_updates', { install, automatic: false }));
    } catch (error) {
      setResult({ status: String(error) });
    } finally {
      setChecking(false);
    }
  }

  return <section className="settings-card settings-updates frosted-panel">
    <h2><Download strokeWidth={1.5}/>Updates</h2>
    {(['auto_updates', 'beta_updates'] as const).map(key =>
      <label key={key} className="flex items-center justify-between gap-3 cursor-pointer">
        {key === 'auto_updates' ? 'Auto updates' : 'Opt-in for beta updates'}
        <input type="checkbox" checked={config[key]} disabled={busy || checking}
          onChange={event => {
            setResult({ status: '' });
            void persist('set_' + key, { enabled: event.target.checked });
          }}/>
      </label>
    )}
    <p className="hi-note">The installed app checks GitHub Releases. An open window asks before installing. In the tray it installs and restarts on its own. Portable copies still need a new ZIP.</p>
    <div className="flex flex-wrap gap-2">
      <button className="hi-action" disabled={busy || checking} onClick={() => void check(false)}>Check for updates</button>
      {result.available && <button className="hi-action hi-primary" disabled={busy || checking} onClick={() => void check(true)}>Install and restart</button>}
    </div>
    <p role="status" className="hi-note">{result.status || (config.beta_updates ? 'Checking stable releases and prereleases.' : 'Stable releases only.')}</p>
  </section>;
}
