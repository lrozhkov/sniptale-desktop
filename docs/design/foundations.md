# Desktop foundations

[ADR 0008](../architecture/adr/0008-tauri-presentation-boundary.md) owns the shared Tauri/web boundary. The [delivery plan](delivery-plan.md) records implementation and proof. Use the Sniptale web design system as the visual reference.

## Capture surface

Use a compact floating toolbar as the primary capture surface. Make capture type, source, primary action, and recording state available without a settings window. Put appearance and language in a separate application settings window. Combine capture source and per-recording quality in one compact popup.

For a region, freeze the desktop before the user drags. Dim the area outside the selection. Show the original pixels inside a light dashed outline with dark gaps. Keep the outline and the shade out of the result. Use the same frozen pixels for a screenshot. For video, release the frozen image before live capture starts. Escape or a right click cancels the selection. Cancel if the panel loses focus or the display layout changes.

For video, let the user select a specific window or keep the active window option. Keep the selected window when focus changes. Show the video frame size in physical pixels. Include only visible borders. For an odd dimension, repeat the last pixel or row to make the frame even. Apply a size change only during recording. Restore the initial placement if the window still has the applied placement. If the main window closes, finish the recording. Do not select a different window.

Show the available windows directly in the source menu. Show a loading message until the list is ready. If the list fails to load, keep the current selection and let the user refresh it. Mark a selected window with a pin. Show its title when space permits. Keep the full title in the control description when available. If the window becomes unavailable before recording, offer the window list again. Wait for the user to start recording.

Put the system sound, microphone, and camera controls next to the video source. Keep device choices in the current session. Let the user select a camera without opening it. Explain that a check of the available formats briefly opens that camera. Show at most one preview. Hide it during a pause. Do not show the preview if the system cannot exclude it from screen capture.

Let the user add windows after selection of the main window. Show the number of selected windows and keep a separate size for each window. Allow up to four video sources including the main source and cameras. Save each source to a separate file in the selected folder. If an additional source stops early, keep the other sources active. Show how many files were saved. Keep partial results and recovery instructions visible.

Use the Sniptale web Glass Toolbar for surface depth and control grouping. Keep commands on one row with the drag handle and window controls at opposite ends. Use separate buttons for screenshot and video modes. Keep the full source and quality names in the options menu. When space is limited, use icons with accessible names and tooltips. Preserve the position of recording controls when the pause state changes.

Show the grip response when the user presses the handle. Move the window and its visible region together. Keep the toolbar, its shadow, and all areas that receive input inside the monitor work area throughout a drag. Preserve the grab point until the toolbar reaches an edge. Move the notice above the toolbar before it reaches the taskbar. Use the side with more space for the full options menu. Keep this side when the user expands the settings. Keep the labels and choices in one list. Reduce the vertical spacing when space is limited.

Keep the desktop window size and position constant when a menu opens, expands, or closes. Limit the window region to the panel, visible messages, and open controls. Let clicks outside this area reach the desktop. Keep the source, quality, and frame rate controls visible. Put the other options in a section that the user can expand.

Show a confirmation for four seconds after a save, discard, or cancellation. Show the remaining time with a thin line. Pause the countdown while the pointer is over the confirmation or the user moves the toolbar. In reduced motion, hide the line and keep the timer. Do not remove errors or requests for user action on a timer.

Distinguish area selection from system work. Show a selection icon while the user chooses an area. In reduced motion, show a static waiting icon during system work.

Keep ordinary commands neutral. Use indigo for the primary command and active tools. Use a stronger stroke, a check mark, or a frame to show selection without color. Keep hover, press, selection, expansion, focus, and pending state separate. Show keyboard focus indicators only during keyboard interaction. A mouse click must not show a keyboard frame. Use one primary command per task region.

Use the image editor's thin selection frame for active controls. Pair it with a change in stroke weight, text weight, or a check mark. Keep resize handles for resizable objects.

## Application settings

Use the Sniptale web settings page for navigation and the video inspector for parameter groups. Show one heading for the current section. Keep labels and values in grouped rows with shared edges. At narrow widths, put the navigation above the form and stack row values below their labels.

Scroll the navigation and the form independently. Start each newly selected section at its heading. Keep the requested field visible on a direct setup request.

Apply appearance and language immediately. Show the capture profile and result delivery as separate draft scopes. Keep each draft and its error when users open another section. Apply or revert only the active draft scope.

Group the profile sections under one label. Put the dirty marker on that label. Put the delivery marker on the After capture entry. Show which groups have changes before the user discards them.

An explicit setup request selects Capture and moves focus to the folder button. A sound request selects Audio and focuses the source control. Preserve drafts in the open window. Do not change focus after a later user action.

Explain the effects of the delivery draft before the user applies it. When the user requests a choice after capture, describe PNG review and MP4 publication separately. Require an explicit replacement if the selected browser disappears.

Identify duplicate shortcuts next to the affected controls. Keep the previous binding when a user cancels entry. Rust validates and registers the shortcuts when the user applies the profile.

## Shared visual inputs

`ui/src/styles/tokens.css` owns web colors, type defaults, radii, and motion values. Match the Sniptale web palette in `packages/ui/src/styles/design-tokens.css`. Use a cool canvas, opaque panels, separate field and surface states, and a theme-specific foreground for primary actions. Consumers use semantic roles instead of local palette copies.

Use the bundled Golos UI face through the stable Sniptale Interface family. Keep the exact upstream font license. Use regular body text and restrained heading emphasis. Interface family, size, line height, weight, and foreground remain independent roles. Measure actual strings when selecting control geometry.

Declare shared CSS layer order before component styles. Use 32 px controls with 16 px icons and 6 px gaps on the standard toolbar. Press feedback must keep selected surfaces and hit targets in place. Dismiss controls keep neutral chrome. Unselected quality choices show hover feedback. Use one consistent icon family. Preserve icon geometry during hover and expansion. Use the shared chevron component and reserved selection-check column. Preserve compact toolbar geometry and the source system's quiet utility controls. Do not create decorative dashboards, oversized selectors, or repeated branding inside forms. The sandbox chrome is documentation. It is not the application window.

## Accessibility and adaptation

Normal text requires 4.5:1 contrast. Large text requires 3:1. Essential control marks and focus indicators require 3:1 against adjacent colors. Evaluate actual composited surfaces. Branding yields to accessibility and forced colors.

Support English, Russian, expanded text, RTL, and narrow viewports. Scale the whole toolbar, including icons and spacing. Use logical inline/block geometry. Keep essential actions reachable without horizontal page scrolling. Provide full accessible values when visible text is shortened. [Localization](localization.md) owns messages and language fallback.

Use semantic HTML controls with complete accessible names. A toolbar has one Tab entry and arrow/Home/End navigation. Moving focus does not activate a tool. Menus support keyboard opening, item navigation, Escape, outside dismissal, and focus return. A native system dialog keeps its platform lifecycle.

## Actions and state

Activate pointer commands once on release inside the target. Cancellation, drag outside, interruption, and release outside must not dispatch. Preserve corresponding Space, Enter, Escape, Tab, and Shift+Tab behavior.

Rust supplies operation state and command availability. Pending UI prevents duplicate interaction without replacing backend admission. A failed action preserves relevant input and explains recovery. Show status outside the toolbar layout. A status change must not move the toolbar. Do not expose raw backend errors or payloads.

Use checkboxes for draft values that require Apply. Use switches only for immediate settings. Preserve existing Apply, Cancel, persistence, and destination-selection timing. A failed Apply preserves the draft. Closing a dirty draft offers a clear discard decision and restores focus when editing continues.

Put the action icon beside the question in each application dialog. Explain the effect of the action before the controls. Give initial focus to the safe choice. Identify destructive actions with text, an icon, and the danger color. If a request expires, show the error and a Close button. Remove the approval controls.

Show one confirmation for a local save. Use the toolbar receipt for the same capture or the destination dialog. Keep the system notification for a background save when neither surface confirms the result. Always report errors.

## Motion and system integration

Use short local transitions for state changes. Do not delay input, move hit targets, or add decorative idle animation. Respect reduced motion, contrast, transparency, and system theme preferences. Keep focus and valid input across theme, size, and language changes.

Use a 120 ms transition for control feedback. Use a 170 ms reveal for popups, dialogs, and operation feedback. Position menu text without transforms. Use opacity for the menu reveal. Keep the measured toolbar outside these animations. Disable reveal motion and spinner rotation when the system requests reduced motion.

The Windows capture window requests capture exclusion through Tauri. Keep the toolbar, its popups, and its confirmation dialog in that window. Verify full-screen recording with the panel visible on the recorded monitor.

System menus, tray behavior, file dialogs, and permission prompts remain explicit integration boundaries. Browser screenshots do not prove their behavior. Closing the capture panel releases presentation resources while the Rust agent continues. Reopening projects the current backend snapshot.

## Screenshot results

Show one compact result window after an opted-in screenshot. Keep the capture toolbar ready for another capture. Let users enlarge the preview or move between pending screenshots.

Copy is the primary quick action for screenshots. Local save and browser delivery report their own outcomes. Close and Escape keep the result pending. Opening results from the tray must not start a recovery attempt.

## Capture and recovery

Use the saved profile as the default. Keep temporary toolbar settings in memory when the user closes the toolbar. Apply them to subsequent captures from the toolbar until the user resets them or exits Sniptale. When a saved default changes, clear only the corresponding temporary value. Keep the last valid duration while the user corrects invalid input. Do not write temporary settings to the profile or apply them to active recordings, hotkeys, or tray commands. Give system audio and the microphone separate controls on the video toolbar. Let the user select a microphone and adjust each recording level without changing the system volume. Keep the selected device when its input is off. Do not substitute another device if the selected microphone is unavailable. If both inputs are off, save video without an audio track. Keep the same delivery options.

Let the user set the duration limit, cursor visibility, and pointer data collection in the options. The toolbar can use the configured delivery route, request a decision after capture, or restrict delivery to the local folder. It cannot select a new browser target.

Keep the system border when Windows requires it. If Windows confirms borderless capture, use four short, rounded marks on the visible corners of the recording window. Show them only when that window is active. Keep them out of the recording and let pointer input pass through. Hide the marks if the window or capture exclusion cannot be verified.

If Windows provides neither API for borderless capture, the system shows a border during recording. If both APIs are available, recording requires approval for borderless capture. Do not start a recording if Windows denies access, if only one API is available, or if the capability check fails.

Separate the result list from the command that retries deliveries. A row can show a local publication and a pending browser transfer at the same time. Keep both states visible after a clipboard operation. Show an explicit choice if the user has no default browser profile. Use the registered browser family and its stable registration number to distinguish profiles.

An individual retry applies to one retained job. Refresh the list without repeating the action. Explain partial results and keep usable entries available. Ask for confirmation before the user discards an active recording from the toolbar or the tray.
