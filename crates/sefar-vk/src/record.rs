// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What a command buffer holds: each command with all it needs, but for
//! what Vulkan lets change until it is carried out.
use crate::vk::*;

/// Which of the three numbers for a stencil is set.
#[derive(Clone, Copy)]
pub enum Mark {
    Read,
    Write,
    Value,
}

#[derive(Clone)]
pub enum Cmd {
    BeginPass {
        pass: u64,
        frame: u64,
        area: Rect2D,
        clear: Vec<ClearValue>,
    },
    NextSubpass,
    EndPass,
    Pipeline(u64),
    Vertices {
        first: u32,
        /// Buffer, offset.
        all: Vec<(u64, u64)>,
    },
    Indices {
        buffer: u64,
        offset: u64,
        kind: i32,
    },
    Sets {
        first: u32,
        sets: Vec<u64>,
        offsets: Vec<u32>,
    },
    Push {
        offset: u32,
        bytes: Vec<u8>,
    },
    Viewport(Viewport),
    Scissor(Rect2D),
    Offset {
        constant: f32,
        slope: f32,
    },
    Mix([f32; 4]),
    Marks {
        /// Front, back, or both.
        faces: u32,
        what: Mark,
        value: u8,
    },
    Draw {
        count: u32,
        instances: u32,
        first: u32,
        first_instance: u32,
    },
    DrawIndexed {
        count: u32,
        instances: u32,
        first: u32,
        add: i32,
        first_instance: u32,
    },
    ClearAttachments {
        what: Vec<ClearAttachment>,
        areas: Vec<ClearRect>,
    },
    ClearColor {
        image: u64,
        color: [f32; 4],
        ranges: Vec<ImageSubresourceRange>,
    },
    ClearDepth {
        image: u64,
        value: ClearDepthStencilValue,
        ranges: Vec<ImageSubresourceRange>,
    },
    CopyBuffer {
        from: u64,
        to: u64,
        parts: Vec<BufferCopy>,
    },
    FillBuffer {
        to: u64,
        offset: u64,
        size: u64,
        value: u32,
    },
    Upload {
        from: u64,
        to: u64,
        parts: Vec<BufferImageCopy>,
    },
    Download {
        from: u64,
        to: u64,
        parts: Vec<BufferImageCopy>,
    },
    CopyImage {
        from: u64,
        to: u64,
        parts: Vec<ImageCopy>,
    },
    Blit {
        from: u64,
        to: u64,
        parts: Vec<ImageBlit>,
        linear: bool,
    },
    /// Four samples a pixel become one.
    Resolve {
        from: u64,
        to: u64,
        parts: Vec<ImageResolve>,
    },
    Event(u64, bool),
    BeginQuery(u64, u32),
    EndQuery(u64, u32),
    ResetQueries(u64, u32, u32),
    Timestamp(u64, u32),
    /// Said once when it is carried out.
    Missing(&'static str),
}
