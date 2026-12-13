//! Platform AudioToolbox FFI (macOS `ExtAudioFile` in-memory AAC decoder +
//! low-latency `AudioQueue` real-time stereo output), plus a non-macOS no-op stub.

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::c_void;
    use std::ptr;
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    use super::super::{CallbackState, MIXER_RATE, PcmClip, lock_core};

    type OSStatus = i32;
    type AudioFormatID = u32;
    type AudioFormatFlags = u32;
    type AudioFileTypeID = u32;
    type AudioFileID = *mut c_void;
    type ExtAudioFileRef = *mut c_void;
    type AudioQueueRef = *mut c_void;
    type AudioQueueBufferRef = *mut AudioQueueBuffer;

    const NO_ERR: OSStatus = 0;
    const K_AUDIO_FORMAT_LINEAR_PCM: AudioFormatID = u32::from_be_bytes(*b"lpcm");
    const K_LINEAR_PCM_FLAG_IS_FLOAT: AudioFormatFlags = 1 << 0;
    const K_LINEAR_PCM_FLAG_IS_PACKED: AudioFormatFlags = 1 << 3;
    const K_AUDIO_FILE_M4A_TYPE: AudioFileTypeID = u32::from_be_bytes(*b"m4af");
    const K_EXT_AUDIO_FILE_PROP_CLIENT_FORMAT: u32 = u32::from_be_bytes(*b"cfmt");

    const BUFFER_FRAMES: usize = 512;
    const BUFFER_COUNT: usize = 4;
    const BYTES_PER_FRAME: usize = 2 * std::mem::size_of::<f32>();
    const BUFFER_BYTES: usize = BUFFER_FRAMES * BYTES_PER_FRAME;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct AudioStreamBasicDescription {
        sample_rate: f64,
        format_id: AudioFormatID,
        format_flags: AudioFormatFlags,
        bytes_per_packet: u32,
        frames_per_packet: u32,
        bytes_per_frame: u32,
        channels_per_frame: u32,
        bits_per_channel: u32,
        reserved: u32,
    }

    fn stereo_f32_asbd() -> AudioStreamBasicDescription {
        AudioStreamBasicDescription {
            sample_rate: f64::from(MIXER_RATE),
            format_id: K_AUDIO_FORMAT_LINEAR_PCM,
            format_flags: K_LINEAR_PCM_FLAG_IS_FLOAT | K_LINEAR_PCM_FLAG_IS_PACKED,
            bytes_per_packet: BYTES_PER_FRAME as u32,
            frames_per_packet: 1,
            bytes_per_frame: BYTES_PER_FRAME as u32,
            channels_per_frame: 2,
            bits_per_channel: 32,
            reserved: 0,
        }
    }

    #[repr(C)]
    struct AudioBuffer {
        number_channels: u32,
        data_byte_size: u32,
        data: *mut c_void,
    }

    #[repr(C)]
    struct AudioBufferList {
        number_buffers: u32,
        buffers: [AudioBuffer; 1],
    }

    #[repr(C)]
    struct AudioQueueBuffer {
        audio_data_bytes_capacity: u32,
        audio_data: *mut c_void,
        audio_data_byte_size: u32,
        user_data: *mut c_void,
        packet_description_capacity: u32,
        packet_descriptions: *mut c_void,
        packet_description_count: u32,
    }

    type AudioQueueOutputCallback =
        unsafe extern "C" fn(*mut c_void, AudioQueueRef, AudioQueueBufferRef);
    type AudioFileReadProc =
        unsafe extern "C" fn(*mut c_void, i64, u32, *mut c_void, *mut u32) -> OSStatus;
    type AudioFileGetSizeProc = unsafe extern "C" fn(*mut c_void) -> i64;

    #[link(name = "AudioToolbox", kind = "framework")]
    unsafe extern "C" {
        fn AudioFileOpenWithCallbacks(
            in_client_data: *mut c_void,
            in_read_func: AudioFileReadProc,
            in_write_func: *const c_void,
            in_get_size_func: AudioFileGetSizeProc,
            in_set_size_func: *const c_void,
            in_file_type_hint: AudioFileTypeID,
            out_audio_file: *mut AudioFileID,
        ) -> OSStatus;
        fn AudioFileClose(in_audio_file: AudioFileID) -> OSStatus;

        fn ExtAudioFileWrapAudioFileID(
            in_file_id: AudioFileID,
            in_for_writing: u8,
            out_ext_audio_file: *mut ExtAudioFileRef,
        ) -> OSStatus;
        fn ExtAudioFileSetProperty(
            in_ext_audio_file: ExtAudioFileRef,
            in_property_id: u32,
            in_property_data_size: u32,
            in_property_data: *const c_void,
        ) -> OSStatus;
        fn ExtAudioFileRead(
            in_ext_audio_file: ExtAudioFileRef,
            io_number_frames: *mut u32,
            io_data: *mut AudioBufferList,
        ) -> OSStatus;
        fn ExtAudioFileDispose(in_ext_audio_file: ExtAudioFileRef) -> OSStatus;

        fn AudioQueueNewOutput(
            in_format: *const AudioStreamBasicDescription,
            in_callback_proc: AudioQueueOutputCallback,
            in_user_data: *mut c_void,
            in_callback_run_loop: *const c_void,
            in_callback_run_loop_mode: *const c_void,
            in_flags: u32,
            out_aq: *mut AudioQueueRef,
        ) -> OSStatus;
        fn AudioQueueAllocateBuffer(
            in_aq: AudioQueueRef,
            in_buffer_byte_size: u32,
            out_buffer: *mut AudioQueueBufferRef,
        ) -> OSStatus;
        fn AudioQueueEnqueueBuffer(
            in_aq: AudioQueueRef,
            in_buffer: AudioQueueBufferRef,
            in_num_packet_descs: u32,
            in_packet_descs: *const c_void,
        ) -> OSStatus;
        fn AudioQueuePrime(
            in_aq: AudioQueueRef,
            in_number_of_frames_to_prepare: u32,
            out_number_of_frames_prepared: *mut u32,
        ) -> OSStatus;
        fn AudioQueueStart(in_aq: AudioQueueRef, in_start_time: *const c_void) -> OSStatus;
        fn AudioQueuePause(in_aq: AudioQueueRef) -> OSStatus;
        fn AudioQueueStop(in_aq: AudioQueueRef, in_immediate: u8) -> OSStatus;
        fn AudioQueueDispose(in_aq: AudioQueueRef, in_immediate: u8) -> OSStatus;
    }

    struct MemReader<'a> {
        bytes: &'a [u8],
    }

    unsafe extern "C" fn mem_read_proc(
        client_data: *mut c_void,
        in_position: i64,
        request_count: u32,
        buffer: *mut c_void,
        actual_count: *mut u32,
    ) -> OSStatus {
        if client_data.is_null() || buffer.is_null() || actual_count.is_null() || in_position < 0 {
            return -50;
        }
        // SAFETY: `client_data` points to `MemReader` alive for the entire decode call.
        let reader = unsafe { &*(client_data as *const MemReader<'_>) };
        let pos = in_position as usize;
        if pos >= reader.bytes.len() {
            // SAFETY: checked non-null above.
            unsafe { *actual_count = 0 };
            return NO_ERR;
        }
        let avail = (reader.bytes.len() - pos).min(request_count as usize);
        // SAFETY: source slice is within `reader.bytes` and destination holds `request_count` bytes.
        unsafe {
            ptr::copy_nonoverlapping(reader.bytes.as_ptr().add(pos), buffer as *mut u8, avail);
            *actual_count = avail as u32;
        }
        NO_ERR
    }

    unsafe extern "C" fn mem_get_size_proc(client_data: *mut c_void) -> i64 {
        if client_data.is_null() {
            return 0;
        }
        // SAFETY: `client_data` points to `MemReader` alive for the entire decode call.
        let reader = unsafe { &*(client_data as *const MemReader<'_>) };
        reader.bytes.len() as i64
    }

    struct AudioFileGuard(AudioFileID);
    impl Drop for AudioFileGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was opened by `AudioFileOpenWithCallbacks`.
                let status = unsafe { AudioFileClose(self.0) };
                if status != NO_ERR {
                    eprintln!("thoughtbox: AudioFileClose returned {status}");
                }
            }
        }
    }

    struct ExtAudioFileGuard(ExtAudioFileRef);
    impl Drop for ExtAudioFileGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was opened by `ExtAudioFileWrapAudioFileID`.
                let status = unsafe { ExtAudioFileDispose(self.0) };
                if status != NO_ERR {
                    eprintln!("thoughtbox: ExtAudioFileDispose returned {status}");
                }
            }
        }
    }

    /// Decodes an embedded `.m4a` AAC asset directly from memory using macOS `ExtAudioFile`.
    pub(in super::super) fn decode_m4a_to_stereo(bytes: &[u8]) -> Option<PcmClip> {
        let mut reader = MemReader { bytes };
        let mut audio_file: AudioFileID = ptr::null_mut();
        // SAFETY: `reader` outlives both `AudioFileGuard` and `ExtAudioFileGuard`.
        let status = unsafe {
            AudioFileOpenWithCallbacks(
                (&mut reader as *mut MemReader<'_>).cast::<c_void>(),
                mem_read_proc,
                ptr::null(),
                mem_get_size_proc,
                ptr::null(),
                K_AUDIO_FILE_M4A_TYPE,
                &mut audio_file,
            )
        };
        if status != NO_ERR || audio_file.is_null() {
            eprintln!("thoughtbox: AudioFileOpenWithCallbacks failed ({status})");
            return None;
        }
        let af_guard = AudioFileGuard(audio_file);

        let mut ext_file: ExtAudioFileRef = ptr::null_mut();
        // SAFETY: `af_guard.0` is a valid open `AudioFileID`.
        let status = unsafe { ExtAudioFileWrapAudioFileID(af_guard.0, 0, &mut ext_file) };
        if status != NO_ERR || ext_file.is_null() {
            eprintln!("thoughtbox: ExtAudioFileWrapAudioFileID failed ({status})");
            return None;
        }
        let ext_guard = ExtAudioFileGuard(ext_file);

        let client_fmt = stereo_f32_asbd();
        // SAFETY: `client_fmt` matches `kExtAudioFileProperty_ClientDataFormat`.
        let status = unsafe {
            ExtAudioFileSetProperty(
                ext_guard.0,
                K_EXT_AUDIO_FILE_PROP_CLIENT_FORMAT,
                std::mem::size_of::<AudioStreamBasicDescription>() as u32,
                (&client_fmt as *const AudioStreamBasicDescription).cast::<c_void>(),
            )
        };
        if status != NO_ERR {
            eprintln!("thoughtbox: ExtAudioFileSetProperty(ClientDataFormat) failed ({status})");
            return None;
        }

        const CHUNK_FRAMES: usize = 4096;
        let mut chunk = vec![0.0_f32; CHUNK_FRAMES * 2];
        let mut out = Vec::new();
        loop {
            let mut frames_read = CHUNK_FRAMES as u32;
            let mut abl = AudioBufferList {
                number_buffers: 1,
                buffers: [AudioBuffer {
                    number_channels: 2,
                    data_byte_size: (chunk.len() * std::mem::size_of::<f32>()) as u32,
                    data: chunk.as_mut_ptr().cast::<c_void>(),
                }],
            };
            // SAFETY: `abl` points to `chunk` which holds `CHUNK_FRAMES * 2` floats.
            let status = unsafe { ExtAudioFileRead(ext_guard.0, &mut frames_read, &mut abl) };
            if status != NO_ERR {
                eprintln!("thoughtbox: ExtAudioFileRead failed ({status})");
                return None;
            }
            if frames_read == 0 {
                break;
            }
            out.extend_from_slice(&chunk[..(frames_read as usize * 2)]);
        }
        drop(ext_guard);
        drop(af_guard);
        if out.is_empty() {
            None
        } else {
            Some(PcmClip { samples: out })
        }
    }

    unsafe extern "C" fn audio_queue_callback(
        in_user_data: *mut c_void,
        in_aq: AudioQueueRef,
        in_buffer: AudioQueueBufferRef,
    ) {
        if in_user_data.is_null() || in_buffer.is_null() {
            return;
        }
        // SAFETY: `in_user_data` is a pinned `Box<Arc<CallbackState>>` owned by `LiveQueue`
        // which disposes the queue before freeing the box.
        let state = unsafe { &*(in_user_data as *const Arc<CallbackState>) };
        if state.draining.load(Ordering::Acquire) {
            return;
        }
        // SAFETY: `in_buffer` was allocated with capacity `BUFFER_BYTES`.
        let buf = unsafe { &mut *in_buffer };
        let sample_count = (buf.audio_data_bytes_capacity as usize / std::mem::size_of::<f32>())
            .min(BUFFER_FRAMES * 2);
        // SAFETY: `audio_data` is valid for `sample_count` `f32` elements.
        let out =
            unsafe { std::slice::from_raw_parts_mut(buf.audio_data.cast::<f32>(), sample_count) };
        {
            let mut core = lock_core(&state.core);
            let still_active = core.render_into(out);
            state.active.store(still_active, Ordering::Relaxed);
        }
        buf.audio_data_byte_size = (sample_count * std::mem::size_of::<f32>()) as u32;
        // SAFETY: re-enqueues the filled buffer back into the running AudioQueue.
        let status = unsafe { AudioQueueEnqueueBuffer(in_aq, in_buffer, 0, ptr::null()) };
        if status != NO_ERR {
            state.active.store(false, Ordering::Relaxed);
        }
    }

    pub(in super::super) struct LiveQueue {
        queue: AudioQueueRef,
        buffers: [AudioQueueBufferRef; BUFFER_COUNT],
        user_data: *mut Arc<CallbackState>,
        running: bool,
        primed: bool,
    }

    impl LiveQueue {
        pub(in super::super) fn open(state: Arc<CallbackState>) -> Result<Self, String> {
            let asbd = stereo_f32_asbd();
            let user_data = Box::into_raw(Box::new(state));
            let mut queue: AudioQueueRef = ptr::null_mut();
            // SAFETY: `asbd` and `user_data` are valid; callback runs on CoreAudio's thread.
            let status = unsafe {
                AudioQueueNewOutput(
                    &asbd,
                    audio_queue_callback,
                    user_data.cast::<c_void>(),
                    ptr::null(),
                    ptr::null(),
                    0,
                    &mut queue,
                )
            };
            if status != NO_ERR || queue.is_null() {
                // SAFETY: queue creation failed, reclaim `user_data`.
                unsafe { drop(Box::from_raw(user_data)) };
                return Err(format!("AudioQueueNewOutput failed ({status})"));
            }

            let mut live = Self {
                queue,
                buffers: [ptr::null_mut(); BUFFER_COUNT],
                user_data,
                running: false,
                primed: false,
            };
            for slot in &mut live.buffers {
                let mut buf: AudioQueueBufferRef = ptr::null_mut();
                // SAFETY: `live.queue` is a valid open AudioQueue.
                let status =
                    unsafe { AudioQueueAllocateBuffer(live.queue, BUFFER_BYTES as u32, &mut buf) };
                if status != NO_ERR || buf.is_null() {
                    return Err(format!("AudioQueueAllocateBuffer failed ({status})"));
                }
                *slot = buf;
            }
            live.enqueue_silent_lead_in()?;
            live.prime();
            Ok(live)
        }

        fn enqueue_silent_lead_in(&mut self) -> Result<(), String> {
            for &buf in &self.buffers {
                if buf.is_null() {
                    continue;
                }
                // SAFETY: `buf` has capacity `BUFFER_BYTES` and is not currently queued.
                unsafe {
                    ptr::write_bytes((*buf).audio_data, 0, BUFFER_BYTES);
                    (*buf).audio_data_byte_size = BUFFER_BYTES as u32;
                    let enq = AudioQueueEnqueueBuffer(self.queue, buf, 0, ptr::null());
                    if enq != NO_ERR {
                        return Err(format!("AudioQueueEnqueueBuffer failed ({enq})"));
                    }
                }
            }
            Ok(())
        }

        fn prime(&mut self) {
            if self.primed {
                return;
            }
            // SAFETY: `self.queue` is valid and has silent lead-in buffers enqueued.
            let status = unsafe { AudioQueuePrime(self.queue, 0, ptr::null_mut()) };
            if status == NO_ERR {
                self.primed = true;
            } else {
                eprintln!("thoughtbox: AudioQueuePrime returned {status}");
            }
        }

        pub(in super::super) fn ensure_running(&mut self) {
            if self.running {
                return;
            }
            self.prime();
            // SAFETY: `self.queue` is a valid primed AudioQueue.
            let status = unsafe { AudioQueueStart(self.queue, ptr::null()) };
            if status == NO_ERR {
                self.running = true;
            } else {
                eprintln!("thoughtbox: AudioQueueStart returned {status}");
            }
        }

        pub(in super::super) fn pause(&mut self) {
            if !self.running {
                return;
            }
            // SAFETY: `self.queue` is a valid AudioQueue.
            let status = unsafe { AudioQueuePause(self.queue) };
            if status == NO_ERR {
                self.running = false;
                self.primed = false;
            } else {
                eprintln!("thoughtbox: AudioQueuePause returned {status}");
            }
        }

        /// Immediately stops the queue, flushes any in-flight audio buffers, and re-arms
        /// clean silent lead-in buffers so the next start never replays stale audio.
        pub(in super::super) fn stop_and_clear(&mut self) {
            if self.user_data.is_null() {
                return;
            }
            // SAFETY: `self.user_data` is alive for the lifetime of `LiveQueue`.
            let state = unsafe { &*self.user_data };
            state.draining.store(true, Ordering::Release);
            // SAFETY: immediate stop returns all enqueued buffers synchronously to the callback.
            let status = unsafe { AudioQueueStop(self.queue, 1) };
            state.draining.store(false, Ordering::Release);
            self.running = false;
            self.primed = false;
            if status != NO_ERR {
                eprintln!("thoughtbox: AudioQueueStop returned {status}");
                return;
            }
            if let Err(err) = self.enqueue_silent_lead_in() {
                eprintln!("thoughtbox: failed to re-arm silent buffers after stop: {err}");
                return;
            }
            self.prime();
        }
    }

    impl Drop for LiveQueue {
        fn drop(&mut self) {
            if !self.user_data.is_null() {
                // SAFETY: `self.user_data` is still valid until freed below.
                let state = unsafe { &*self.user_data };
                state.draining.store(true, Ordering::Release);
            }
            if !self.queue.is_null() {
                // SAFETY: disposes the queue immediately so no callbacks fire before freeing `user_data`.
                let status = unsafe { AudioQueueDispose(self.queue, 1) };
                if status != NO_ERR {
                    eprintln!("thoughtbox: AudioQueueDispose returned {status}");
                }
            }
            if !self.user_data.is_null() {
                // SAFETY: queue has been disposed; safe to reclaim `user_data`.
                unsafe { drop(Box::from_raw(self.user_data)) };
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use std::sync::Arc;

    use super::super::{CallbackState, PcmClip};

    pub(in super::super) fn decode_m4a_to_stereo(_bytes: &[u8]) -> Option<PcmClip> {
        None
    }

    pub(in super::super) struct LiveQueue;

    impl LiveQueue {
        pub(in super::super) fn open(_state: Arc<CallbackState>) -> Result<Self, String> {
            Err("AudioToolbox is only available on macOS".to_string())
        }

        pub(in super::super) fn ensure_running(&mut self) {}
        pub(in super::super) fn pause(&mut self) {}
        pub(in super::super) fn stop_and_clear(&mut self) {}
    }
}

pub(super) use imp::{LiveQueue, decode_m4a_to_stereo};
