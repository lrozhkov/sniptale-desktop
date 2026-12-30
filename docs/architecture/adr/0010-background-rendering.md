# ADR 0010. Explicit background export on Windows

This decision extends [ADR 0009](0009-render-job-controls.md) for a verified Windows profile. The editor remains the default renderer. A user can select Desktop to continue a job after the editor closes. An isolated Windows trial completed the remaining frames after the browser closed. The trial showed no consistent time advantage when start and transfer costs were included.

## Owners

Keep the resident lifetime in [ADR 0001](0001-resident-media-worker-ownership.md). The application coordinates one active job. The panel has no resource authority under [ADR 0008](0008-tauri-presentation-boundary.md). Closing the panel or disconnecting the browser invalidates no completed input. A disconnect ends the grants for that connection. A job that has already started can finish without a connection.

The protocol owner checks the versioned recipe, plan and snapshot. The application requires an authenticated selected controller and separate consent for this job. Bind the consent to the installation, extension, browser family, profile and immutable request. A new session must register again. A new project or generation needs a new consent. Stop work on revocation, a change of owner or explicit Quit. Do not start a worker during recovery.

The transfer owner stores the protected job and checks each block and whole object. Serialize updates against the committed version. A successful upload response confirms a durable offset. Bind a short-lived loopback listener to one direction, range and object on one connection. A failed exchange consumes its ticket. A retry requires a new grant. No ticket, source, recipe or output belongs in logs.

The recording owner provides a separate offline pipeline. It uses a dedicated WebView2 surface for the packaged Sniptale compositor and Media Foundation for H.264 and AAC. A bounded queue connects the two threads. The surface has no Tauri commands, network access or file access. It can read only packaged resources and the checked input of its own job. Do not execute code from a project. Close the surface and encoder when the job ends. Give capture priority.

## Profile and recovery

Offer a profile only to a compatible peer and only after proof of the packaged engine and codec path. The first profile accepts an uncut MP4 with one AVC track, one unchanged AAC track and a solid background. It uses the balanced preset, 160 by 90 pixels and 30 frames per second for 12 seconds. Reject all other edits and unverified profiles. Each output timestamp comes from the frame index. Verify the complete output before delivery.

Limit the input and result to 16 MiB each and a block to 1 MiB. Keep every input until completion or cancellation. Incomplete uploads expire after 24 hours without a committed block. Automatic delivery ends seven days after verification. Expiration does not acknowledge delivery. Keep a ready result until the owner confirms the exact size and digest after durable publication or explicitly discards it. A release must match the acknowledged or cancelled job. A stale completion cannot replace a newer job.
