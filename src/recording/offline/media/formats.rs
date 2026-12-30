//! Media types for the one negotiated profile and the formats allowed at decoder output.
#![allow(unsafe_code)]

use windows::{
    Win32::{
        Foundation::E_POINTER,
        Media::MediaFoundation::{
            CODECAPI_AVEncCommonMaxBitRate, CODECAPI_AVEncCommonRateControlMode,
            CODECAPI_AVEncMPVDefaultBPictureCount, ICodecAPI, IMFAttributes, IMFMediaType,
            IMFTransform, MF_E_ATTRIBUTENOTFOUND, MF_E_INVALIDMEDIATYPE,
            MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, MF_MT_AAC_PAYLOAD_TYPE,
            MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
            MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
            MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
            MF_MT_GEOMETRIC_APERTURE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE,
            MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO,
            MF_MT_SUBTYPE, MF_MT_TRANSFER_FUNCTION, MF_MT_VIDEO_NOMINAL_RANGE,
            MF_MT_VIDEO_PRIMARIES, MF_MT_YUV_MATRIX, MFAudioFormat_AAC, MFAudioFormat_PCM,
            MFCreateAttributes, MFCreateMediaType, MFMediaType_Audio, MFMediaType_Video,
            MFNominalRange_16_235, MFVideoFormat_H264, MFVideoFormat_NV12,
            MFVideoInterlace_Progressive, MFVideoPrimaries_BT709, MFVideoTransFunc_sRGB,
            MFVideoTransferMatrix_BT709, eAVEncCommonRateControlMode_PeakConstrainedVBR,
            eAVEncH264VProfile_Main,
        },
        System::Variant::VARIANT,
    },
    core::{GUID, Interface, Result},
};

use super::{
    budget::Track,
    samples::{FPS, HEIGHT, RATE, WIDTH},
};

const VIDEO_BPS: u32 = 2_000_000;
const AUDIO_BPS: u32 = 128_000;

pub(super) fn attributes() -> Result<IMFAttributes> {
    let mut store = None;
    // SAFETY: the writable option is live until MF initializes this COM reference.
    unsafe { MFCreateAttributes(&raw mut store, 3)? };
    store.ok_or_else(|| E_POINTER.into())
}

fn media(major: &GUID, subtype: &GUID) -> Result<IMFMediaType> {
    // SAFETY: the new COM object is exclusively configured using stable format GUIDs.
    unsafe {
        let ty = MFCreateMediaType()?;
        ty.SetGUID(&MF_MT_MAJOR_TYPE, major)?;
        ty.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        Ok(ty)
    }
}

fn pair(first: u32, second: u32) -> u64 {
    u64::from(first) << 32 | u64::from(second)
}

fn video(subtype: &GUID) -> Result<IMFMediaType> {
    let ty = media(&MFMediaType_Video, subtype)?;
    // SAFETY: the owned type is configured before the encoder takes a COM reference.
    unsafe {
        ty.SetUINT64(&MF_MT_FRAME_SIZE, pair(WIDTH, HEIGHT))?;
        ty.SetUINT64(&MF_MT_FRAME_RATE, pair(FPS, 1))?;
        ty.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        ty.SetUINT32(
            &MF_MT_INTERLACE_MODE,
            MFVideoInterlace_Progressive.0.cast_unsigned(),
        )?;
        ty.SetUINT32(
            &MF_MT_VIDEO_PRIMARIES,
            MFVideoPrimaries_BT709.0.cast_unsigned(),
        )?;
        ty.SetUINT32(
            &MF_MT_TRANSFER_FUNCTION,
            MFVideoTransFunc_sRGB.0.cast_unsigned(),
        )?;
        ty.SetUINT32(
            &MF_MT_YUV_MATRIX,
            MFVideoTransferMatrix_BT709.0.cast_unsigned(),
        )?;
        ty.SetUINT32(
            &MF_MT_VIDEO_NOMINAL_RANGE,
            MFNominalRange_16_235.0.cast_unsigned(),
        )?;
        if subtype == &MFVideoFormat_H264 {
            ty.SetUINT32(&MF_MT_AVG_BITRATE, VIDEO_BPS)?;
            ty.SetUINT32(
                &MF_MT_MPEG2_PROFILE,
                eAVEncH264VProfile_Main.0.cast_unsigned(),
            )?;
        } else {
            ty.SetUINT32(&MF_MT_DEFAULT_STRIDE, WIDTH)?;
        }
    }
    Ok(ty)
}

fn audio(subtype: &GUID) -> Result<IMFMediaType> {
    let ty = media(&MFMediaType_Audio, subtype)?;
    // SAFETY: the owned type always describes a stereo 48 kHz input or its AAC-LC encoding.
    unsafe {
        ty.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        ty.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
        ty.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        if subtype == &MFAudioFormat_AAC {
            ty.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, AUDIO_BPS / 8)?;
            ty.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
            ty.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)?;
            ty.SetUINT32(&MF_MT_AVG_BITRATE, AUDIO_BPS)?;
        } else {
            ty.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            ty.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 4)?;
        }
    }
    Ok(ty)
}

pub(super) fn encoder(mft: &IMFTransform, track: Track) -> Result<()> {
    // SAFETY: these two system encoders each use one synchronous input and output on stream 0.
    // AVC requires its compressed type first and AAC requires its uncompressed type first.
    unsafe {
        match track {
            Track::Video => {
                // On Windows 10, changing these options after type negotiation produced
                // invalid H.264 references. Configure them before generating the AVC header.
                let api = mft.cast::<ICodecAPI>()?;
                property(
                    &api,
                    &CODECAPI_AVEncCommonRateControlMode,
                    eAVEncCommonRateControlMode_PeakConstrainedVBR
                        .0
                        .cast_unsigned(),
                )?;
                property(&api, &CODECAPI_AVEncCommonMaxBitRate, VIDEO_BPS * 2)?;
                property(&api, &CODECAPI_AVEncMPVDefaultBPictureCount, 0)?;
                mft.SetOutputType(0, &video(&MFVideoFormat_H264)?, 0)?;
                mft.SetInputType(0, &video(&MFVideoFormat_NV12)?, 0)?;
            }
            Track::Audio => {
                mft.SetInputType(0, &audio(&MFAudioFormat_PCM)?, 0)?;
                mft.SetOutputType(0, &audio(&MFAudioFormat_AAC)?, 0)?;
            }
        }
    }
    Ok(())
}

fn property(api: &ICodecAPI, key: &GUID, value: u32) -> Result<()> {
    // SAFETY: the GUID and initialized VT_UI4 live through each synchronous codec call.
    let actual = unsafe {
        api.SetValue(key, &VARIANT::from(value))?;
        api.GetValue(key)?
    };
    require(u32::try_from(&actual)? == value)
}

fn require(condition: bool) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(MF_E_INVALIDMEDIATYPE.into())
    }
}

pub(super) fn compressed(ty: &IMFMediaType, track: Track) -> Result<u32> {
    // SAFETY: read only scalar attributes of a live compressed type. Validate before decoding.
    unsafe {
        let major = ty.GetGUID(&MF_MT_MAJOR_TYPE)?;
        let subtype = ty.GetGUID(&MF_MT_SUBTYPE)?;
        match track {
            Track::Video => {
                require(
                    major == MFMediaType_Video
                        && subtype == MFVideoFormat_H264
                        && ty.GetUINT64(&MF_MT_FRAME_SIZE)? == pair(WIDTH, HEIGHT),
                )?;
                Ok(0)
            }
            Track::Audio => {
                let channels = ty.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?;
                require(
                    major == MFMediaType_Audio
                        && subtype == MFAudioFormat_AAC
                        && ty.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)? == RATE
                        && matches!(channels, 1 | 2),
                )?;
                Ok(channels)
            }
        }
    }
}

pub(super) fn decoder(mft: &IMFTransform, track: Track, channels: u32) -> Result<()> {
    // SAFETY: enumerate a bounded set on the single output stream. Accept only the checked type
    // and repeat the same check after a decoder announces a format change.
    unsafe {
        for index in 0..16 {
            let ty = mft.GetOutputAvailableType(0, index)?;
            let subtype = ty.GetGUID(&MF_MT_SUBTYPE)?;
            match track {
                Track::Video if subtype == MFVideoFormat_NV12 => visible_area(&ty)?,
                Track::Audio
                    if subtype == MFAudioFormat_PCM
                        && ty.GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE)? == 16
                        && ty.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)? == RATE
                        && ty.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? == channels => {}
                _ => continue,
            }
            return mft.SetOutputType(0, &ty, 0);
        }
    }
    Err(MF_E_INVALIDMEDIATYPE.into())
}

fn visible_area(ty: &IMFMediaType) -> Result<()> {
    let nominal = pair(WIDTH, HEIGHT);
    // SAFETY: the decoder type is live. Both aperture keys hold a 16-byte MFVideoArea. Only an
    // absent attribute permits fallback, never an oversized or malformed aperture.
    unsafe {
        let size = ty.GetUINT64(&MF_MT_FRAME_SIZE)?;
        require(size == nominal || size == pair(WIDTH, HEIGHT.next_multiple_of(16)))?;
        let mut present = false;
        for key in [MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_GEOMETRIC_APERTURE] {
            let mut aperture = [0; 16];
            let mut len = 0;
            match ty.GetBlob(&raw const key, &mut aperture, Some(&raw mut len)) {
                Err(e) if e.code() == MF_E_ATTRIBUTENOTFOUND => continue,
                other => other?,
            }
            require(
                len == 16
                    && aperture[..8] == [0; 8]
                    && aperture[8..12] == WIDTH.to_le_bytes()
                    && aperture[12..] == HEIGHT.to_le_bytes(),
            )?;
            present = true;
        }
        require(size == nominal || present)
    }
}
