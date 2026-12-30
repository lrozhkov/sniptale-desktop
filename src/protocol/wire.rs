use super::recording_events::{
    AppRecordingEventsAvailableMessage, AppRecordingEventsChunkMessage,
    AppRecordingEventsManifestMessage, ExtensionRecordingEventsAckMessage,
    ExtensionRecordingEventsChunkRequestMessage, ExtensionRecordingEventsManifestRequestMessage,
};
use super::trajectory::{
    AppRecordingAttachmentAvailableMessage, AppRecordingAttachmentChunkMessage,
    AppRecordingAttachmentManifestMessage, ExtensionRecordingAttachmentAckMessage,
    ExtensionRecordingAttachmentChunkRequestMessage,
    ExtensionRecordingAttachmentManifestRequestMessage,
};
use serde::{Deserialize, Serialize};

use super::{
    control::controller::{AppControllerLeaseMessage, ExtensionControllerAcquireMessage},
    control::handshake::{AppHelloMessage, ExtensionHelloMessage},
    control::media_commands::{
        AppCommandAcceptedMessage, ExtensionRecordingControlCommandMessage,
        ExtensionRecordingStartCommandMessage, ExtensionScreenshotCaptureCommandMessage,
    },
    control::settings::{AppSettingsAcceptedMessage, ExtensionSettingsSyncMessage},
    control::status::{AppPongMessage, ExtensionPingMessage},
    control::tray::{
        AppOpenSettingsRequestedMessage, AppTrayActionRequestedMessage,
        ExtensionTrayActionResultMessage,
    },
    media::failure::AppOperationFailedMessage,
    media::recording::{
        AppRecordingChunkMessage, AppRecordingProgressMessage, AppRecordingStartedMessage,
        AppRecordingStoppedMessage, ExtensionRecordingAckMessage,
        ExtensionRecordingChunkRequestMessage, ExtensionRecordingRejectMessage,
    },
    media::screenshot::{
        AppScreenshotChunkMessage, AppScreenshotCommitMessage, AppScreenshotStartMessage,
        ExtensionScreenshotAckMessage, ExtensionScreenshotChunkRequestMessage,
        ExtensionScreenshotRejectMessage,
    },
};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "type")]
pub(crate) enum WireMessage {
    #[serde(rename = "app.recording.set.offer")]
    AppSetOffer(Box<super::recording_set::Envelope<super::recording_set::Offer>>),
    #[serde(rename = "extension.recording.set.chunkRequest")]
    ExtensionSetRequest(Box<super::recording_set::Envelope<super::recording_set::BlockRequest>>),
    #[serde(rename = "app.recording.set.chunk")]
    AppSetChunk(Box<super::recording_set::Envelope<super::recording_set::BlockPayload>>),
    #[serde(rename = "extension.recording.set.ack")]
    ExtensionSetAck(Box<super::recording_set::Envelope<super::recording_set::Ack>>),
    #[serde(rename = "extension.recording.set.reject")]
    ExtensionSetReject(Box<super::recording_set::Envelope<super::recording_set::Reject>>),
    #[serde(rename = "app.recording.set.withdraw")]
    AppSetWithdraw(Box<super::recording_set::Envelope<super::recording_set::Withdraw>>),
    #[serde(rename = "extension.recording.set.history")]
    ExtensionSetHistory(Box<super::recording_set::Envelope<super::recording_set::History>>),
    #[serde(rename = "app.recording.set.history")]
    AppSetHistory(Box<super::recording_set::Envelope<super::recording_set::History>>),
    #[serde(rename = "extension.render.request")]
    ExtensionRenderRequest(Box<super::render::ExtensionRenderRequestMessage>),
    #[serde(rename = "app.render.reply")]
    AppRenderReply(Box<super::render::AppRenderReplyMessage>),
    #[serde(rename = "extension.recording.events.manifest.request")]
    ExtensionRecordingEventsManifestRequest(Box<ExtensionRecordingEventsManifestRequestMessage>),
    #[serde(rename = "app.recording.events.manifest")]
    AppRecordingEventsManifest(Box<AppRecordingEventsManifestMessage>),
    #[serde(rename = "extension.recording.events.chunk.request")]
    ExtensionRecordingEventsChunkRequest(Box<ExtensionRecordingEventsChunkRequestMessage>),
    #[serde(rename = "app.recording.events.chunk")]
    AppRecordingEventsChunk(Box<AppRecordingEventsChunkMessage>),
    #[serde(rename = "extension.recording.events.ack")]
    ExtensionRecordingEventsAck(Box<ExtensionRecordingEventsAckMessage>),
    #[serde(rename = "app.recording.events.available")]
    AppRecordingEventsAvailable(Box<AppRecordingEventsAvailableMessage>),
    #[serde(rename = "extension.recording.attachment.manifest.request")]
    ExtensionRecordingAttachmentManifestRequest(
        Box<ExtensionRecordingAttachmentManifestRequestMessage>,
    ),
    #[serde(rename = "app.recording.attachment.manifest")]
    AppRecordingAttachmentManifest(Box<AppRecordingAttachmentManifestMessage>),
    #[serde(rename = "extension.recording.attachment.chunk.request")]
    ExtensionRecordingAttachmentChunkRequest(Box<ExtensionRecordingAttachmentChunkRequestMessage>),
    #[serde(rename = "app.recording.attachment.chunk")]
    AppRecordingAttachmentChunk(Box<AppRecordingAttachmentChunkMessage>),
    #[serde(rename = "extension.recording.attachment.ack")]
    ExtensionRecordingAttachmentAck(Box<ExtensionRecordingAttachmentAckMessage>),
    #[serde(rename = "app.recording.attachment.available")]
    AppRecordingAttachmentAvailable(Box<AppRecordingAttachmentAvailableMessage>),
    #[serde(rename = "app.connection.closed")]
    AppConnectionClosed(Box<super::control::status::AppConnectionClosedMessage>),
    #[serde(rename = "extension.hello")]
    ExtensionHello(Box<ExtensionHelloMessage>),
    #[serde(rename = "app.hello")]
    AppHello(Box<AppHelloMessage>),
    #[serde(rename = "extension.controller.acquire")]
    ExtensionControllerAcquire(Box<ExtensionControllerAcquireMessage>),
    #[serde(rename = "app.controller.lease")]
    AppControllerLease(Box<AppControllerLeaseMessage>),
    #[serde(rename = "extension.settings.sync")]
    ExtensionSettingsSync(Box<ExtensionSettingsSyncMessage>),
    #[serde(rename = "app.settings.accepted")]
    AppSettingsAccepted(Box<AppSettingsAcceptedMessage>),
    #[serde(rename = "extension.ping")]
    ExtensionPing(Box<ExtensionPingMessage>),
    #[serde(rename = "app.pong")]
    AppPong(Box<AppPongMessage>),
    #[serde(rename = "app.tray.actionRequested")]
    AppTrayActionRequested(Box<AppTrayActionRequestedMessage>),
    #[serde(rename = "extension.tray.actionResult")]
    ExtensionTrayActionResult(Box<ExtensionTrayActionResultMessage>),
    #[serde(rename = "app.openSettings.requested")]
    AppOpenSettingsRequested(Box<AppOpenSettingsRequestedMessage>),
    #[serde(rename = "extension.screenshot.capture")]
    ExtensionScreenshotCaptureCommand(Box<ExtensionScreenshotCaptureCommandMessage>),
    #[serde(rename = "extension.recording.start")]
    ExtensionRecordingStartCommand(Box<ExtensionRecordingStartCommandMessage>),
    #[serde(rename = "extension.recording.control")]
    ExtensionRecordingControlCommand(Box<ExtensionRecordingControlCommandMessage>),
    #[serde(rename = "app.command.accepted")]
    AppCommandAccepted(Box<AppCommandAcceptedMessage>),
    #[serde(rename = "app.screenshot.start")]
    AppScreenshotStart(Box<AppScreenshotStartMessage>),
    #[serde(rename = "app.screenshot.chunk")]
    AppScreenshotChunk(Box<AppScreenshotChunkMessage>),
    #[serde(rename = "app.screenshot.commit")]
    AppScreenshotCommit(Box<AppScreenshotCommitMessage>),
    #[serde(rename = "extension.screenshot.chunkRequest")]
    ExtensionScreenshotChunkRequest(Box<ExtensionScreenshotChunkRequestMessage>),
    #[serde(rename = "extension.screenshot.ack")]
    ExtensionScreenshotAck(Box<ExtensionScreenshotAckMessage>),
    #[serde(rename = "extension.screenshot.reject")]
    ExtensionScreenshotReject(Box<ExtensionScreenshotRejectMessage>),
    #[serde(rename = "app.recording.started")]
    AppRecordingStarted(Box<AppRecordingStartedMessage>),
    #[serde(rename = "app.recording.progress")]
    AppRecordingProgress(Box<AppRecordingProgressMessage>),
    #[serde(rename = "app.recording.stopped")]
    AppRecordingStopped(Box<AppRecordingStoppedMessage>),
    #[serde(rename = "extension.recording.chunkRequest")]
    ExtensionRecordingChunkRequest(Box<ExtensionRecordingChunkRequestMessage>),
    #[serde(rename = "app.recording.chunk")]
    AppRecordingChunk(Box<AppRecordingChunkMessage>),
    #[serde(rename = "extension.recording.ack")]
    ExtensionRecordingAck(Box<ExtensionRecordingAckMessage>),
    #[serde(rename = "extension.recording.reject")]
    ExtensionRecordingReject(Box<ExtensionRecordingRejectMessage>),
    #[serde(rename = "app.operation.failed")]
    AppOperationFailed(Box<AppOperationFailedMessage>),
}
