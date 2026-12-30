# ADR 0008: Shared web presentation through Tauri

Status: accepted on 2026-11-02. The first complete Windows workflow is verified. The [delivery plan](../../design/delivery-plan.md) records proof and remaining release checks.

## Decision

Use one web interface and the existing Rust core. Tauri owns the application window and the internal bridge. Existing owners retain product rules and operating-system adapters. This decision extends the [owner map](../module-ownership.md). It does not replace it.

The frontend lives in `ui/`. Application and browser sandbox import the same components, tokens, fonts, and Fluent catalogs. A small typed client separates presentation from transport. Only the application client imports Tauri. The sandbox client provides explicit, controlled fixtures.

Rust owns recording state, command admissibility, settings, publication, and recovery. The frontend retains display preferences and unsaved input. It does not implement another recording state machine. Tauri commands validate input and call coordination in `app/**`. They do not contain capture or storage policy. The public extension protocol remains independent.

Keep system adapters in their existing owners: capture in `capture/**`, recording in `recording/**`, audio in `audio/**`, and global shortcuts in `hotkeys/**`. Platform-neutral models contain no Windows handles, COM objects, registry paths, or platform-specific source identifiers. Extract interfaces only for real operations and lifecycles.

## Platform capabilities

The private panel snapshot reports support, permission, and source availability for each mode and each target within that mode. Components use these facts without testing operating-system names. Rust checks the selected mode and target again when it receives a start command. A denied permission prevents a new capture. It must not prevent the user from stopping an existing recording.

For `active`, use the foreground window. For `list`, allow the user to select a window or use the foreground window. A pinned window still needs owner validation. For `system`, defer selection to the operating system at capture time. Do not enumerate windows or submit a previous binding. A prompt permits a request for access. Cancellation must leave the panel available for another request.

The native folder picker supplies destination paths. The UI preserves their spelling and separators. The settings owner validates destinations. The application owner resolves profile and cache paths independently of the selected destination. A shortcut label can show Win, Super, or Cmd. Keep the existing stored modifier names and distinguish Control from Meta.

Run the [shared browser checks](../../../ui/README.md#check-the-frontend) for presentation changes. Browser fixtures do not prove native support. Linux and macOS remain unsupported until their actual adapters and integration checks pass.

## Lifecycle and security

Keep one resident runtime and one authority for tray, shortcuts, and recording. Closing a web panel hides presentation. It does not stop the agent or an active recording. Reopening requests the current Rust snapshot. Do not launch a second resident runtime from Tauri.

Bundle trusted local frontend assets. Restrict Tauri capabilities to required windows and operations. Do not grant remote origins access to application commands. Validate commands in Rust even when the corresponding control is disabled. Media streams do not pass through UI JSON. Existing storage, IPC authorization, and extension-origin checks remain in force.

[Official Tauri capabilities](https://v2.tauri.app/security/capabilities/) define bridge permissions. [Official API mocking](https://v2.tauri.app/develop/tests/mocking/) supports browser-side transport tests. Neither mechanism replaces owner validation or proves capture support.

The capture panel can request a bounded count of unfinished results. When the results window reads the list, Rust sends only the count to the panel in `desktop-pending-count`. An incomplete read gives an unknown count. Neither channel can return identifiers, paths, or media to the panel. The periodic capture projection uses the active profile in memory. It does not scan the transfer stores.

Only the results window can request a preview, select a destination for an unassigned screenshot, or request recovery of a specific job. Rust limits each list to 32 entries and reports overflow or partial availability. It sends a retry to the existing publication worker. The [data handling rules](../../security/data-handling.md) govern retained sources.

## Migration and Win32 retirement

First complete one vertical scenario: floating capture toolbar, request dispatch, authoritative progress, and completion or recoverable failure. Demonstrate the shared components with browser fixtures. Then connect the same components to Windows capture through the existing coordination.

Keep the installed Win32 UI as a temporary fallback until the corresponding Tauri scenario passes its integration checks. Remove each replaced presentation adapter after that proof. Preserve reusable Rust models, owner tests, settings authority, capture adapters, and recording adapters. Do not continue developing the abandoned native component catalog or its FlaUI interaction driver. Retire migration-only dependencies and tooling when the web sandbox replaces them.

A browser fixture is marked as a simulation and does not publish files. Test component behavior in the browser. Use targeted Windows checks for window focus, dragging, tray lifecycle, permissions, capture, and installed provenance. A style change must not require Rust, EXE, or MSI builds.

## Acceptance

The browser sandbox starts with one documented command. The application imports its demonstrated components. Windows capture completes through the existing owners. Closing and reopening the panel preserves backend state. Unsupported capabilities have clear explanations. Existing security and extension contracts remain valid. These are required proofs, not properties guaranteed by selecting Tauri.

## WebView and resource acceptance

Use the system WebView. Do not bundle a complete WebView runtime without an explicit offline-installation requirement. On Windows, document the shared WebView2 prerequisite and any bootstrap download separately from the application package.

Measure installer bytes, installed application bytes, additional runtime bytes, and idle RAM as separate values. Record the OS, runtime version, measurement method, and cold or warm conditions. Do not report only the Rust executable size as the application footprint.

Measure the resident agent before opening the panel, with the panel open, and after closing it. Verify release of the UI renderer and its resources while the Rust agent and any active recording continue. Hiding a live WebView is not evidence of resource release. The intended close behavior destroys the presentation window and WebView, preserves backend state, and recreates presentation from the current snapshot when reopened.

## Application prompts

Connection consent, capture destination choice, and recording-exit confirmation use the shared web components. Rust owns each pending prompt and its deadline. Only the local `application-dialog` window can submit a reply. Rust rejects expired, duplicate, stale, and invalid choices. Closing the window denies consent or retains the capture. The prompt window has no capture, settings-write, file, or shell permissions. Windows still owns folder selection and operating-system permission dialogs.

The separate capture-result window serves pending screenshots. It receives a bounded thumbnail for the selected screenshot. Its scoped commands can copy, publish, or request delivery for that result. The capture panel can open the result window.
