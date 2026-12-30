import type { Availability, CaptureClient, CaptureRequest, CaptureSnapshot, WindowSelection } from '../client/types';

export type FixtureScenario = 'success' | 'permission-denied' | 'save-failed' | 'unsupported' | 'pending' | 'setup-required' | 'command-refused' | 'connection-failed' | 'window-lost' | 'camera-lost';
const available: Availability = { supported: true, permission: 'granted', sourceAvailable: true };
const capability = <T extends WindowSelection>(windowSelection:T) => ({
  ...available, windowSelection, targets: {
    region: { ...available }, display: { ...available }, window: { ...available },
  },
});
const defaultCapabilities = ():CaptureSnapshot['capabilities'] => ({
  screenshot: capability('active'), video: capability('list'),
});
const initial = (): CaptureSnapshot => ({
  toolbar: {revision:0, overrides:{video:{}}},
  revision: 0, operationEpoch: 0, defaultQuality: 'balanced', setupRequired:false, phase: 'idle', kind: 'screenshot', elapsedMs: 0, commands: ['start'], outcome: null,
  setup: {
    microphone:'default', inputs:null,
    audio: 'mixed', fps: 30, videoCursor: true, screenshotCursor: false, collectPointerEvents: false,
    maxDurationSeconds: 3600, ask: false, targetLabel: null,
  },
  capabilities: defaultCapabilities(),
});

/** Explicit demo responses. These scripts never capture, publish, or model backend policy. */
export class FixtureCaptureClient implements CaptureClient {
  private state = initial();
  private listeners = new Set<(state: CaptureSnapshot) => void>();
  private failures = new Set<() => void>();
  private timers: number[] = [];
  scenario: FixtureScenario = 'success';
  pendingCount = async () => 2;
  windows = async () => this.scenario === 'window-lost' ? [] : [
    {key:Array<number>(32).fill(5), label:'Sniptale Studio — Chromium', width:1240, height:760, resizable:true, maximizable:true},
    {key:Array<number>(32).fill(6), label:'Player', width:840, height:600, resizable:false, maximizable:false},
  ];
  snapshot = async () => structuredClone(this.state);
  subscribe = async (listener: (state: CaptureSnapshot) => void, onFailure: () => void) => {
    this.listeners.add(listener); this.failures.add(onFailure);
    return () => { this.listeners.delete(listener); this.failures.delete(onFailure); };
  };
  capabilities = (scenario:'system'|'screenshot-only'|'deny-window'|'deny-video'|'no-foreground'|'default') => {
    const capabilities = defaultCapabilities();
    const { screenshot, video } = capabilities;
    switch (scenario) {
      case 'system':
        screenshot.windowSelection = video.windowSelection = 'system';
        screenshot.targets.window.permission = video.targets.window.permission = 'prompt';
        break;
      case 'screenshot-only': video.supported = false; break;
      case 'deny-window': video.targets.window.permission = 'denied'; break;
      case 'deny-video': video.permission = 'denied'; break;
      case 'no-foreground': video.targets.window.sourceAvailable = false; break;
    }
    this.emit({capabilities});
  };
  cancelSelection = () => {
    if (this.state.phase !== 'selecting') throw new Error('No selection in progress');
    this.emit({phase:'complete', commands:['start'], outcome:'cancelled'});
  };
  reset(scenario: FixtureScenario) {
    this.timers.forEach(window.clearTimeout);
    this.timers = [];
    this.scenario = scenario;
    const fresh = initial();
    fresh.operationEpoch = this.state.operationEpoch + 1;
    if (scenario === 'setup-required') { fresh.setupRequired = true; fresh.setup = null; fresh.commands = []; }
    if (scenario === 'unsupported') {
      fresh.setup = null;
      fresh.setupRequired = true; // Unsupported capability takes precedence over missing setup.
      fresh.commands = [];
      fresh.capabilities.screenshot.supported = false;
      fresh.capabilities.video.supported = false;
    }
    this.emit(fresh);
    if (scenario === 'connection-failed') this.failures.forEach((fail) => fail());
  }
  private emit(patch: Partial<CaptureSnapshot>) {
    this.state = { ...this.state, ...patch, revision: this.state.revision + 1 };
    this.listeners.forEach((listener) => listener(structuredClone(this.state)));
  }
  private later(delay: number, patch: Partial<CaptureSnapshot>) {
    this.timers.push(window.setTimeout(() => this.emit(patch), delay));
  }
  command = async (request: CaptureRequest) => {
    if (request.command === 'inputs') {
      if (!this.state.setup) throw 'unavailable';
      this.emit({setup:{...this.state.setup, inputs:{system:true, microphones:[
        {key:Array<number>(32).fill(1), label:'USB Microphone', default:true},
        {key:Array<number>(32).fill(2), label:'Studio Audio Interface — External microphone (USB 2.0 input)', default:false},
      ]}}});
      return;
    }
    if (request.command === 'cameras' || request.command === 'formats') {
      if (!this.state.setup) throw 'unavailable';
      const choices = this.state.setup.cameras ?? [
        {key:Array<number>(32).fill(8), label:'HD Camera', formats:null},
        {key:Array<number>(32).fill(9), label:'Studio Camera · USB', formats:null},
      ];
      const unplugged = this.scenario === 'camera-lost' && request.command === 'cameras' &&
        this.state.toolbar.overrides.video.additional?.some(item => item.kind === 'camera');
      const cameras = (unplugged ? choices.filter(item => item.key[0] !== 9) : choices)
        .map(item => request.command === 'formats' && item.key.join() === request.key.join()
        ? {...item, formats:[{width:1280,height:720,fps:30},{width:640,height:480,fps:30}]} : item);
      this.emit({setup:{...this.state.setup, cameras}});
      return;
    }
    if ('expectedSession' in request && request.expectedSession !== this.state.toolbar.revision) throw 'rejected';
    if (request.command === 'configure') {
      this.emit({toolbar:{revision:request.expectedSession + 1, overrides:request.overrides}});
      return;
    }
    if (request.expectedEpoch !== this.state.operationEpoch) throw new Error('Stale fixture action');
    if (request.command === 'open-folder') return;
    if (this.scenario === 'command-refused') throw 'busy';
    if (this.scenario === 'window-lost' && request.command === 'start' && request.options.target === 'window') {
      const capabilities = structuredClone(this.state.capabilities);
      capabilities[request.options.kind].targets.window.sourceAvailable = false;
      this.emit({capabilities});
      throw 'source-unavailable';
    }
    const { command } = request;
    if (request.command === 'start') {
      const { options } = request;
      const systemWindow = options.target === 'window' && this.state.capabilities[options.kind].windowSelection === 'system';
      this.emit({ operationEpoch: this.state.operationEpoch + 1, phase: options.target === 'region' || systemWindow ? 'selecting' : 'starting', kind: options.kind, commands: [], outcome: null });
      if (this.scenario === 'pending' || systemWindow) return;
      if (this.scenario === 'permission-denied') {
        this.later(700, { phase: 'failed', commands: ['start'], outcome: 'permission-denied' });
      } else if (options.kind === 'video') {
        this.later(800, { phase: 'recording', commands: ['pause', 'stop', 'discard'], elapsedMs: 12500 });
      } else {
        this.later(700, { phase: 'saving', commands: [] });
        this.later(1400, this.scenario === 'save-failed'
          ? { phase: 'failed', commands: ['start'], outcome: 'save-failed' }
          : { phase: 'complete', commands: ['start'], outcome: 'saved' });
      }
    } else if (command === 'pause') {
      this.emit({ phase: 'paused', commands: ['resume', 'stop', 'discard'] });
    } else if (command === 'resume') {
      this.emit({ phase: 'recording', commands: ['pause', 'stop', 'discard'] });
    } else if (command === 'discard') {
      this.emit({ phase: 'complete', commands: ['start'], outcome: 'discarded' });
    } else {
      this.emit({ phase: 'saving', commands: [] });
      this.later(800, this.scenario === 'save-failed'
        ? { phase: 'failed', commands: ['start'], outcome: 'save-failed' }
        : { phase: 'complete', commands: ['start'], outcome: 'saved' });
    }
  };
}
