# Shared desktop UI messages. Keep identifiers and variable names unchanged.
# User values, file paths, protocol identifiers, and machine output are not translations.

-brand-name = Sniptale
sandbox-title = { -brand-name } — Native design sandbox · { $version }
sandbox-heading = { -brand-name } / Components
sandbox-description = Native specimen · in-memory fixtures · no capture or settings writes
sandbox-theme-label = Theme
sandbox-language-label = Language
theme-light = Light
theme-dark = Dark
theme-contrast = System contrast colors
theme-change-failed = The theme could not change. Your previous theme is still active. Try again.
language-system = System language
navigation-capture = Capture
navigation-video = Video
command-capture-fixture = Capture (fixture)
command-secondary = Menu fixture…
command-reset-counter = Reset counter
commands-heading = Commands · neutral hierarchy
values-heading = Draft values
field-include-cursor = Include cursor
field-pending-fixture = Simulate pending action
field-save-folder-fixture = Save folder (synthetic value)
field-hotkey-specimen = Shortcut · Escape cancels; Delete clears
shortcut-press = Press shortcut…
shortcut-accepted = Shortcut saved in memory. No global shortcut was registered.
shortcut-cancelled = Shortcut entry cancelled. Your previous value is unchanged.
shortcut-cleared = Shortcut cleared in this fixture.
shortcut-unset = Set shortcut…
shortcut-invalid = Add Ctrl, Shift, Alt, or Win to a letter or number.
shortcut-conflict = Ctrl+Shift+V is reserved in this fixture. Choose another shortcut.
feedback-ready = Ready. Try Tab, Space, press/drag/release, and theme changes.
feedback-counter-reset = Ready. Counter reset.
feedback-capture-selected = Capture page selected.
feedback-video-selected = Video page selected.
feedback-activation-count =
    { $count ->
        [one] Activated once. The fixture did not capture media.
       *[other] Activated { $count } times. The fixture did not capture media.
    }
sandbox-footer = { $version } · { $locale } · native component candidate · docs/design/foundations.md

menu-mode = Mode
menu-local = Local capture
menu-browser = Browser destination (fixture)
menu-unavailable = Unavailable in this fixture
menu-selected = Menu action selected. No product command was sent.
menu-cancelled = Menu dismissed. No product command was sent.

panel-all-screens = All screens
panel-busy = A capture is in progress. Please wait.
panel-capture = Take screenshot
panel-discard = Discard recording
panel-finalizing = Saving recording…
panel-menu = More options
panel-pause = Pause
panel-paused = Recording paused
panel-preparing = Preparing recording…
panel-ready = Ready to capture
panel-record = Start recording
panel-recording = Recording
panel-region = Region
panel-resume = Resume
panel-screen = Current screen
panel-screenshot = Screenshot
panel-select-region = Drag to select. Release to capture. Esc cancels.
panel-select-window = Captures the window you used before opening this panel.
panel-settings = Settings
panel-stop = Stop and save
panel-target-label = Capture area
panel-unavailable = Capture is unavailable. Open settings to check your save location.
panel-video = Video
panel-window = Active window

sandbox-scene-label = Preview
sandbox-scene-components = Components
sandbox-scene-capture-panel = Capture panel

panel-screenshot-done = Screenshot complete (preview).
panel-saved = Recording saved (preview).
panel-discarded = Recording discarded (preview).

choice-unavailable = { $label } (unavailable)
encoder-prefer = Prefer hardware
encoder-software = Software
feedback-appearance-failed = The appearance preference could not be saved. Your previous preference is still active.
feedback-audio-unavailable = This audio source is unavailable. Choose another source.
feedback-hotkey-unavailable = This shortcut is unavailable. Choose another combination.
feedback-microphone-unavailable = The selected microphone is unavailable. Choose another device or refresh the list.
feedback-recording-busy = Stop the recording before applying these changes.
feedback-save-failed = Your changes could not be saved. Keep editing, then try Apply again.
feedback-shortcut-conflict = Choose another shortcut. “{ $action }” already uses this combination.
microphone-name = { $status ->
    [default] { $name } (default)
    [unavailable] { $name } (unavailable)
    [default-unavailable] { $name } (default, unavailable)
   *[available] { $name }
    }
option-automatic = Automatic
quality-balanced = Balanced
quality-high = High
quality-low = Low
quality-ultra = Maximum
settings-apply = Apply
settings-apply-extension = Switch to extension mode
settings-apply-manual = Save and enable local capture
settings-ask-destination = Ask what to do after each capture
settings-audio = Audio
settings-audio-description = Choose which sounds to record.
settings-audio-microphone = Microphone
settings-audio-mixed = System audio and microphone
settings-audio-quality = Audio bitrate
settings-audio-source = Source
settings-audio-system = System audio
settings-cancel = Cancel
settings-capture = Capture
settings-change-folder = Change folder…
settings-choose-local-folder = Choose local folder…
settings-delivery = Result destination
settings-description = Capture, recording and shortcuts
settings-device-default = System default
settings-device-missing = Previously selected microphone (unavailable)
settings-dirty-description = Your changes have not been applied. Keep editing, or discard them.
settings-discard = Discard changes
settings-duration = Maximum duration
settings-encoder = Encoder
settings-extension-description = New capture and recording requests will use the connected browser's settings.
settings-extension-note = Local shortcuts are disabled in extension mode.
settings-extension-title = Use extension mode?
settings-frame-rate = Frame rate
settings-heading = Settings
settings-keep-editing = Keep editing
settings-local-description = Save captures locally, even when the browser is closed.
settings-local-folder = Local folder
settings-microphone = Microphone
settings-pointer-highlights = Collect cursor and click highlights
settings-quality = Quality
settings-refresh-browsers = Refresh browsers
settings-refresh-devices = Refresh devices
settings-save-delivery = Save destination choice
settings-save-location = Save location
settings-screenshot-cursor = Include pointer in screenshots
settings-screenshots = Screenshots
settings-setup-description = Choose a local folder before your first capture. You can also send results to a trusted browser.
settings-setup-note = Your local folder keeps results available when the browser is closed.
settings-setup-title = Choose where to save
settings-shortcuts = Shortcuts
settings-shortcuts-description = Select a field, then press a shortcut. Press Esc to cancel.
settings-system-theme = System
settings-theme = Theme
settings-use-extension = Use extension mode
settings-video = Video
settings-video-bitrate = Video bitrate
settings-video-cursor = Include pointer in video
settings-video-description = Choose the quality and duration for new recordings.
shortcut-capturing = Press a shortcut…
shortcut-not-set = Not set
shortcut-pause-resume = Pause or resume recording
shortcut-record-region = Record region
shortcut-record-screen = Record screen
shortcut-record-window = Record active window
shortcut-region = Capture region
shortcut-screen = Capture screen
shortcut-stop = Stop recording
shortcut-window = Capture active window
value-fps = { $value } fps
value-hours = { $count ->
    [one] { $count } hour
   *[other] { $count } hours
    }
value-kbps = { $value } kbps
value-mbps = { $value } Mbps
value-minutes = { $count ->
    [one] { $count } minute
   *[other] { $count } minutes
    }
value-seconds = { $count ->
    [one] { $count } second
   *[other] { $count } seconds
    }

settings-choose-folder = Choose a folder

shortcut-needs-modifier = Add a modifier

settings-title = Sniptale — Settings

panel-title = Sniptale capture
panel-needs-destination = Choose a save folder in Settings before capture.
panel-setup = Set up capture

# $state is localized recording status. $time is active recording time in mm:ss.
panel-recording-time = { $state } · { $time }

panel-no-window = Activate the window you want to capture, then reopen this panel.

# Shared web presentation. The browser sandbox and Tauri use these messages.
web-theme = Appearance
web-system = System
web-language = Language
web-capture-toolbar = Capture toolbar
web-capture-kind = Capture type
web-move-panel = Move capture toolbar
web-hide-panel = Hide capture toolbar
web-hide-panel-recording = Hide toolbar and keep recording
web-hide-panel-paused = Hide toolbar and keep recording paused
web-not-supported = Capture is not supported by this backend. No capture will start
web-mode-unsupported = This capture mode is unavailable. Select another mode
web-source-unsupported = This mode does not support the selected source. Select another source
web-connection-failed = Cannot reach the desktop agent. Reopen the panel to reconnect
web-phase-selecting = Select an area…
web-phase-selecting-window = Choose a window…
web-phase-starting = Starting…
web-phase-saving = Saving…
web-paused = Paused
web-outcome-saved = Saved to your folder
web-outcome-discarded = Recording discarded
web-outcome-permission-denied = Capture permission was denied. Allow screen capture in system settings, then try again
web-outcome-save-failed = Could not save to the folder. Check free space and open Capture results.
web-discard-title = Discard this recording?
web-discard-body = This recording will not be saved. You can continue recording instead.
web-design-system = Design system
web-sandbox = Component sandbox
web-sandbox-note = Simulated backend. No screen capture or file writes.
web-toolbar-title = Capture toolbar
web-toolbar-description = Choose a type and source. Start capture from one floating toolbar.
web-scenario = Scenario
web-scenario-success = Successful capture
web-scenario-permission-denied = Permission denied
web-scenario-save-failed = Save failure
web-scenario-unsupported = Unsupported backend
web-reset = Reset preview
web-open-panel = Show toolbar
web-preview = Preview
web-preview-description = The application imports this toolbar and its components.
web-contract-title = One interface, two clients.
web-contract-description = This preview uses controlled fixtures. The desktop uses a typed Tauri client. Rust owns capture, recording, and saved files.
web-desktop-required = Open this interface in the desktop application, or use /sandbox for simulated components.

web-text-preview = Text preview
web-text-normal = Normal text
web-text-expanded = Expanded text
web-text-rtl = RTL layout (test)
web-text-expanded-rtl = Expanded RTL (test)
web-text-scale = Panel scale

web-scenario-pending = Pending capture

web-capture-options = Capture options
web-source-screen = Screen
web-source-window = Window
web-window-system = Choose a window in the system dialog when you start capture.
web-window-clear = Clear window selection
web-window-clear-required = Clear the previous window selection in the capture options
web-record-window = Window to record
web-window-choose = Choose window
web-window-read-failed = Couldn’t load windows. Refresh the list.
web-window-refresh = Refresh windows
web-window-checking = Looking for window…
web-window-missing = Window unavailable
web-window-empty = No windows available. Open a window and refresh the list.
web-command-window-lost = The recording window is unavailable.
web-camera = Camera
web-camera-options = Choose camera
web-camera-refresh = Refresh cameras
web-camera-loading = Checking…
web-camera-device-missing = Camera unavailable
web-camera-missing = No camera found. Connect a camera and refresh the list.
web-camera-mode = Mode
web-camera-auto = Automatic
web-camera-fps = fps
web-camera-check = Find modes
web-camera-check-hint = The camera turns on briefly to check its modes.
web-camera-preview = Show preview
web-camera-hint = The camera video goes to a separate file in your folder. The screen recording excludes the preview.
web-command-camera-unavailable = Camera unavailable. Check the connection and permissions or turn off the camera on the toolbar.
web-command-preview-unavailable = Sniptale could not exclude the preview. Turn off the preview and try again.
web-window-members = Windows to record
web-window-primary = Main
web-window-add = Add window
web-window-remove = Remove window
web-set-limit = You can record up to four sources including the main one.
web-set-choice-failed = Could not update your choice. Refresh the list and check the recording.
web-set-imported = Videos saved to the library
web-set-history = Sending activity history
web-set-stop-history = Stop sending history
web-set-partial = Available files saved
web-set-unavailable = Some data is unavailable
web-set-ready = Recording saved to folder
web-set-display = Screen or region
web-set-windows = Windows · { $count }
web-set-cameras = Cameras · { $count }
web-set-send = Send all to library
web-set-keep = Keep in folder
web-set-withdraw = Withdraw transfer
web-set-waiting = Waiting for a compatible extension to confirm
web-set-declined = The extension declined the recording
web-set-not-ready = The recording is incomplete or track timing could not be verified. Your files stay in the folder.
web-set-folder = Each source goes to a separate file in your recording folder.
web-set-saved = Files saved to your folder — { $saved }
web-set-interrupted = Some sources stopped early. Saved { $saved } of { $total } files.
web-outcome-partial = Saved { $saved } of { $total } files. Check your folder and retry pending results from the tray menu.
web-outcome-set-failed = Check your folder and free space. Retry pending results from the tray menu.
web-frame-size = Window frame size
web-frame-current = As is
web-frame-maximize = Maximize
web-frame-custom = Custom frame size
web-frame-width = Width in pixels
web-frame-height = Height in pixels
web-frame-apply = Apply frame size
web-frame-cancel = Cancel entry
web-frame-even = Use even dimensions from 2 × 2 to 7680 × 4320.
web-frame-restore = Only while recording
web-recording-quality = Video quality
web-app-settings = Application settings
web-app-settings-description = Appearance and language for the whole application
web-preferences-failed = Settings could not be saved. Try again

web-outcome-capture-failed = Capture failed. Try again
web-outcome-cancelled = Capture cancelled

web-general = General
web-general-description = Appearance and language apply immediately
web-settings-sections = Settings sections
web-bitrate-automatic = Leave empty to use automatic quality settings
web-seconds-short = sec
web-pointer-highlights-detail = Optional pointer movement and click events
web-settings-unavailable = Settings are unavailable · your draft is kept
web-settings-saving = Applying changes…
web-settings-unsaved = Unsaved changes
web-settings-up-to-date = No pending changes
web-settings-preview = Settings preview · simulated data
web-preview-microphone = Preview microphone
web-settings-scenario-ready = Ready
web-settings-scenario-save-failed = Save failure
web-settings-scenario-pending = Applying
web-settings-scenario-unavailable = Unavailable

web-settings-stale = Settings changed elsewhere. Reopen settings before applying your changes
web-settings-invalid = Check the folder, numeric values, and shortcuts, then try Apply again
web-settings-load-failed = Settings could not be loaded
web-settings-loading = Loading settings…
web-retry = Retry

web-delivery-description = Choose how to save files and send them to the extension.
web-delivery-empty = Connect the Sniptale extension to add a browser destination
web-delivery-missing = Destination no longer available
web-preview-browser = Preview browser — Personal

web-setup-required = Choose a local save folder, even if you send captures to your browser.
web-command-busy = Another capture action is running. Try again when it finishes
web-command-rejected = The capture state changed. Check the current controls and try again
web-command-unavailable = This capture action is unavailable. Try again
web-capture-unavailable = Capture is temporarily unavailable
web-scenario-setup-required = Save folder required
web-scenario-command-refused = Command refused
web-scenario-connection-failed = Connection failure

web-window-action-failed = Window action unavailable

web-window-unavailable = Activate the window you want to capture, then return to this panel
web-command-microphone-unavailable = Microphone unavailable. Choose another input or turn off the microphone on the toolbar.
web-no-microphones = No microphones available. Connect or enable a microphone and refresh the list.
web-command-source-unavailable = No capture window is available. Activate the target window and try again
web-scenario-window-lost = Window became unavailable
web-scenario-camera-lost = Camera became unavailable

native-settings-title = Sniptale Settings
native-capture-title = Sniptale Capture

web-dialog-connection-title = Allow this browser connection?
web-dialog-connection-body = This extension can use the launcher below to reconnect to this build of Sniptale without asking again.
web-dialog-extension = Extension
web-dialog-launcher = Launcher
web-dialog-launcher-diagnostic = The launcher name does not verify the identity of the browser.
web-dialog-allow = Allow
web-dialog-deny = Deny
web-dialog-destination-title = Saved to your folder
web-dialog-destination-body = Choose a browser to add a copy to its library.
web-dialog-destination-retained = You can recover the capture. Send it to a browser now or keep it for later.
web-dialog-local-folder = Keep the file in the folder only
web-dialog-later = Keep for later
web-dialog-export-profile = Browser profile
web-dialog-export-job-title = Export this video in the background?
web-dialog-export-job-body = Receive one 12-second video and its background settings. Export to MP4 on this PC even if the browser closes. This profile can retrieve the result for 7 days.
web-dialog-export-job-action = Allow once
web-dialog-restore-export-title = Resume this export?
web-dialog-restore-export-body = Let this profile resume the transfer or retrieve the saved result. A new project needs separate permission.
web-dialog-restore-export-action = Resume
web-dialog-discard-export-title = Delete the exported video?
web-dialog-discard-export-body = The browser has not confirmed that it saved the video. This PC could have the only copy. You cannot undo this action.
web-dialog-discard-export-action = Delete video
web-dialog-quit-recording-title = Stop recording and exit?
web-dialog-quit-recording-body = Sniptale will stop the recording and save the video before it exits.
web-dialog-stop-exit = Stop, save and exit
web-dialog-saved-no-browser = No browsers are connected. Keep the file in the folder or choose a browser later.
web-dialog-retained-no-browser = You can recover the capture. Connect a browser or select a folder in Settings.
web-dialog-unsaved-title = Discard changes?
web-dialog-expired = Request unavailable
web-dialog-unavailable = Close this window and try again.
web-capture-mode = Capture mode
web-video-encoding = Encoding
web-profile-scope = Capture profile
web-delivery-scope = Result delivery
web-settings-revert = Revert

web-result-title = Capture results
web-result-previous = Previous screenshot
web-result-next = Next screenshot
web-result-count = { $current } of { $total }
web-result-expand = Enlarge preview
web-result-compact = Return to compact preview
web-result-image = Screenshot preview
web-result-no-preview = Preview unavailable
web-result-loading = Loading…
web-result-copy = Copy image
web-result-editor = Open in editor
web-folder-failed = File saved. Couldn’t open the folder
web-result-send-all = Send all ({ $count })
web-setup-delivery = Set up automatic delivery
web-folder-auto = Save to folder automatically
web-library-auto = Save to library automatically
web-result-batch-failed = Some screenshots could not be sent. Check the remaining items.
web-result-library = Save to library
web-result-save = Save PNG
web-result-copied = Image copied
web-result-saved = PNG saved
web-result-waiting = Assigned to the selected browser profile. Waiting for confirmation.
web-result-empty = No pending screenshots.
web-result-failure = The action could not be completed. Refresh the result or try again.
web-result-browser-missing = Browser profile unavailable
web-result-working = Working…
web-result-idle = New screenshots appear here when the after-capture prompt is enabled.
web-result-rejected = The browser did not accept the screenshot. Retry with the selected profile.

web-result-choose-profile = Choose a profile
web-result-connect = Connect the extension to use the library.
web-result-copy-failed = Could not copy image. Try copying again.
web-result-save-failed = Check the folder and free space, then retry saving.
web-result-send-failed = Could not confirm delivery. Check the browser profile.
web-result-read-failed = Could not update the results.
web-result-save-retained = PNG save pending. Retry saving to the original folder.
web-result-saving = Saving PNG…
web-result-retain = Copying keeps the screenshot here.
web-result-and-edit = Save to the library and request the editor
web-result-updated = The result list changed.
web-result-remaining = Pending screenshots
web-result-more = Other screenshots are waiting.
web-result-finished = No more pending screenshots.
web-result-close = Close
web-after-capture = After capture
web-delivery-auto-folder = Save screenshots and videos in the local folder.
web-delivery-auto-browser = First try to save a local file, then send it to the selected browser library.
web-delivery-ask-screenshot = Choose whether to copy, save, send or keep the screenshot for later.
web-delivery-ask-recording = Try to save the video locally first, then offer to send it to the browser.
web-delivery-reselect = This browser is unavailable. Choose a different profile or the local folder.
web-delivery-open-folder-settings = Go to save location
web-settings-advanced = Advanced
web-settings-shortcut-conflict = Another action uses this shortcut. Choose another combination.
web-settings-fix-shortcuts = Resolve duplicate shortcuts in Shortcuts.
web-settings-shortcut-invalid = Press Ctrl, Alt, Shift or Win with a letter, number or function key. You can also use Print Screen.

# Tray menus and notifications
web-retained-title = Could not save to the folder
tray-open-panel = Show capture toolbar
tray-retry-pending = Retry pending results
tray-open-folder = Open save folder
tray-quit = Exit Sniptale
tray-current-video = Record current screen
tray-window-video = Record active window
tray-region-video = Record region…
tray-idle = Ready
tray-preparing = Preparing recording
tray-recording = Recording
tray-paused = Paused
tray-saving = Saving recording
tray-tooltip = Sniptale · { $status }
tray-need-folder = Choose a local folder in Capture settings before you start.
tray-saved = Saved to your selected folder.
tray-waiting = Waiting for the selected browser. Open Capture results to see your pending captures.
tray-save-failed = Could not save to the folder. Check access and free space, then retry pending results.
tray-action-failed = This action is unavailable. Check the current status in Sniptale.
tray-connect = Connect the browser extension to use this action.

# Recovery lists only unfinished Desktop captures.
web-recovery-title = Pending results
web-recovery-review = Review screenshots
web-recovery-refresh = Refresh
web-recovery-empty = No pending files or transfers.
web-recovery-more = Some results are outside this list.
web-recovery-partial = Some results could not be loaded.
web-recovery-saved = Saved to folder
web-recovery-unsaved = No local confirmation
web-recovery-waiting = Waiting for browser
web-recovery-rejected = Browser declined
web-recovery-accepted = Request accepted
web-recovery-check = Refresh to check the result.
web-recovery-refused = Could not request recovery. Refresh and retry.
web-recovery-retry = Retry this result
web-recovery-disabled = Retry unavailable
web-capture-pending-results = Pending results
web-capture-setup-on = On
web-capture-setup-off = Off
web-capture-setup-cursor = Show cursor
web-capture-setup-events = Collect cursor and click data
web-capture-setup-ask-video = Save locally, then ask about sending.
web-capture-setup-ask-screenshot = Ask what to do with the screenshot.
web-capture-setup-auto-browser = Local folder, then browser library
web-capture-setup-recipient = Sending requires a browser profile.

web-session-title = Advanced settings
web-quality-balanced = Balanced
web-quality-ultra = Max
web-session-hint = Changes apply until you restart Sniptale.
web-session-edited = Changed
web-session-reset = Restore defaults
web-session-local = Folder only
web-session-ask = Ask
web-session-browser = Library
web-session-invalid-duration = Enter a duration from 1 to 43,200 seconds.
web-input-microphone = Choose microphone
web-input-system = System audio settings
web-capture-level = Recording level
web-device-loading = Finding devices…
web-system-output = Audio from the default Windows output
web-record-short = Record
