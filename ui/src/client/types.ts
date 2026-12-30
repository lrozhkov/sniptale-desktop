export type CaptureKind = 'screenshot' | 'video';
export type CaptureTarget = 'region' | 'display' | 'window';
export type CapturePhase = 'idle' | 'selecting' | 'starting' | 'recording' | 'paused' | 'saving' | 'complete' | 'failed';
export type CaptureCommand = 'start' | 'pause' | 'resume' | 'stop' | 'discard';
export type Availability = {
  supported: boolean;
  permission: 'granted' | 'prompt' | 'denied' | 'not-required';
  sourceAvailable: boolean;
};
export type WindowSelection = 'active' | 'list' | 'system';
export type CaptureCapability<T extends WindowSelection = WindowSelection> = Availability & {
  targets: Record<CaptureTarget, Availability>;
  windowSelection: T;
};
export type Microphone = 'default' | {device:number[]};
export type RecordWindow = {key:number[]; label:string; resizable:boolean; maximizable:boolean; width:number; height:number};
export type WindowSize = 'current' | 'maximized' | {width:number; height:number};
export type SelectedWindow = {key:number[]; size:WindowSize};
export type CameraFormat = {width:number; height:number; fps:number};
export type CameraChoice = {key:number[]; label:string; formats:CameraFormat[] | null};
export type CameraSource = {kind:'camera'; key:number[]; mode?:CameraFormat; preview:boolean};
export type ExtraWindow = {kind:'window'; selection:SelectedWindow};
export type AdditionalSource = ExtraWindow | CameraSource;
export type PanelInputs = {system:boolean; microphones:{key:number[]; label:string; default:boolean}[]};
export type CaptureSetup = {
  audio: 'system' | 'microphone' | 'mixed';
  microphone: Microphone;
  inputs: PanelInputs | null;
  cameras?:CameraChoice[];
  fps: 24 | 30 | 60;
  videoCursor: boolean;
  screenshotCursor: boolean;
  collectPointerEvents: boolean;
  maxDurationSeconds: number;
  ask: boolean;
  targetLabel: string | null;
};
export type CaptureSnapshot = {
  revision: number;
  operationEpoch: number;
  defaultQuality: CaptureQuality;
  setupRequired: boolean;
  setup: CaptureSetup | null;
  toolbar: ToolbarSession;
  phase: CapturePhase;
  kind: CaptureKind;
  elapsedMs: number;
  commands: CaptureCommand[];
  capabilities: { screenshot: CaptureCapability<'active' | 'system'>; video: CaptureCapability };
  files?:{saved:number; total:number; interrupted:number};
  outcome: null | 'saved' | 'partial' | 'set-failed' | 'discarded' | 'permission-denied' | 'save-failed' | 'capture-failed' | 'cancelled';
};
export type CaptureQuality = 'low' | 'balanced' | 'high' | 'ultra';
export type ScreenshotSession = { cursor?: boolean; delivery?: 'local' | 'ask' };
export type VideoSession = ScreenshotSession & {
  window?:SelectedWindow;
  additional?:AdditionalSource[];
  fps?: `fps${CaptureSetup['fps']}`; audio?: CaptureSetup['audio'] | 'silent'; collectPointerEvents?: boolean; maxDurationSeconds?: number;
  microphone?: Microphone; microphoneLevel?: number; systemLevel?: number;
};
export type SettingsSection = 'capture' | 'audio' | 'delivery';
export type ToolbarOverrides = {video:VideoSession; quality?:CaptureQuality; screenshotCursor?:boolean; screenshotDelivery?:ScreenshotSession['delivery']};
export type ToolbarSession = {revision:number; overrides:ToolbarOverrides};
export type CaptureOptions = { kind: 'screenshot'; target: CaptureTarget; session?: ScreenshotSession }
  | { kind: 'video'; target: CaptureTarget; quality: CaptureQuality; session?: VideoSession };
export type CaptureRequest =
  | { command:'open-folder'; expectedEpoch:number }
  | { command:'inputs' }
  | { command:'cameras' }
  | { command:'formats'; key:number[] }
  | { command:'configure'; expectedSession:number; overrides:ToolbarOverrides }
  | { command:'start'; options:CaptureOptions; expectedEpoch:number; expectedSession:number }
  | { command:Exclude<CaptureCommand, 'start'>; expectedEpoch:number };
export interface CaptureClient {
  windows(): Promise<RecordWindow[]>;
  snapshot(): Promise<CaptureSnapshot>;
  pendingCount?(): Promise<number | null>;
  subscribePendingCount?(listener: (count:number | null) => void): Promise<() => void>;
  subscribe(listener: (state: CaptureSnapshot) => void, onFailure: () => void): Promise<() => void>;
  command(request: CaptureRequest): Promise<void>;
}
