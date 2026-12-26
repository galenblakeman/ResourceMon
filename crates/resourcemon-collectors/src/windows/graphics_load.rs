//! Keeps one graphics adapter busy by drawing pictures that nobody sees.
#![allow(unsafe_code)]

use std::{
    ffi::{CStr, c_void},
    time::{Duration, Instant},
};

use crate::{GraphicsWork, PREVIEW};
use windows::{
    Win32::Graphics::{
        Direct3D::{
            D3D_DRIVER_TYPE_UNKNOWN, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Fxc::D3DCompile, ID3DBlob,
        },
        Direct3D11::*,
        Dxgi::{
            Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC},
            CreateDXGIFactory1, IDXGIAdapter1, IDXGIDevice, IDXGIFactory1,
        },
    },
    core::{Error, Interface, PCSTR, s},
};

const WIDTH: u32 = 1_536;
const HEIGHT: u32 = 864;
/// How much work the adapter has waiting, so that it never runs dry.
const QUEUE: usize = 4;
const MOST_DRAWS: u32 = 256;
const HUNG: Duration = Duration::from_secs(5);
/// The side of the picture that the texture phase reads: 64 MiB.
const TEXTURE: u32 = 4_096;
const TRIANGLES: u32 = 256 * 144 * 2;
/// Between two small pictures that show what it draws.
const PREVIEW_EVERY: Duration = Duration::from_millis(100);

const SHADERS: &str = "
cbuffer Scene : register(b0) { float seconds; float scale; };
Texture2D<float4> work : register(t0);

float4 whole(uint vertex : SV_VertexID) : SV_Position
{
    float2 at = float2((vertex << 1) & 2, vertex & 2);
    return float4(at * float2(2, -2) + float2(-1, 1), 0, 1);
}

// A ring with a net of wires that turns above a floor, as WinMon draws it.
float4 arithmetic(float4 position : SV_Position) : SV_Target
{
    float2 at = position.xy * scale;
    // Work for every pixel, also where nothing is.
    float3 value = frac(at.xyx * float3(0.00131, 0.00091, 0.00171));
    [loop] for (int i = 0; i < 48; ++i)
        value = frac(value.yzx * 1.39 + value * value + 0.17);

    float2 screen = (at - float2(768, 432)) / 465;
    float tilt = 0.52 + 0.10 * sin(seconds * 0.85);
    float s = sin(tilt), c = cos(tilt);
    float3 ray = float3(0, -s, c);
    float3 origin = float3(screen.x, -screen.y * c + 2.5 * s, -screen.y * s - 2.5 * c);
    float distance = 1.35;
    [loop] for (int j = 0; j < 30; ++j)
    {
        float3 p = origin + ray * distance;
        float across = length(p.xz) - 0.79;
        float surface = length(float2(across, p.y)) - 0.26;
        if (surface < 0.004)
        {
            float around = atan2(p.z, p.x) * (40 / 6.2831853) + seconds * 1.2;
            float tube = atan2(p.y, across) * (16 / 6.2831853);
            float wire = 1 - smoothstep(0.045, 0.15,
                min(abs(frac(around + 0.5) - 0.5), abs(frac(tube + 0.5) - 0.5)));
            float3 normal = normalize(float3(normalize(p.xz) * across, p.y).xzy);
            float diffuse = saturate(dot(normal, float3(-0.45, 0.66, -0.60)));
            float rim = 1 - saturate(dot(normal, -ray));
            float3 skin = lerp(float3(0.020, 0.047, 0.068), float3(0.026, 0.148, 0.164), diffuse);
            float3 net = lerp(float3(0.04, 0.48, 0.52), float3(0.20, 0.96, 0.91), diffuse);
            return float4(lerp(skin, net, wire) + rim * rim * float3(0.025, 0.12, 0.15) + 0.007 * value, 1);
        }
        distance += surface;
        if (distance > 3.65) break;
    }
    float2 ground = (origin + ray * ((origin.y + 0.35) / -ray.y)).xz;
    float2 net = abs(frac(ground * 3 + 0.5) - 0.5);
    float lines = 1 - smoothstep(0.008, 0.023, min(net.x, net.y));
    float fade = exp2(-0.7 * dot(ground, ground));
    float2 edge = 1 - smoothstep(0.62, 0.98, abs(at / float2(768, 432) - 1));
    // The window has this color around the picture.
    float3 background = float3(7, 12, 15) / 255;
    return float4(background + edge.x * edge.y * (0.007 * value
        + fade * (float3(0.016, 0.085, 0.098) + float3(0.018, 0.071, 0.085) * lines)), 1);
}

float4 grid(uint vertex : SV_VertexID) : SV_Position
{
    uint cell = vertex / 6, corner = vertex % 6;
    float2 offset = corner == 0 ? float2(0, 0) : corner == 1 || corner == 3 ? float2(1, 0)
        : corner == 2 || corner == 5 ? float2(0, 1) : float2(1, 1);
    float2 at = (float2(cell % 256, cell / 256) + offset) / float2(256, 144);
    float wave = sin(at.x * 45 + seconds) * cos(at.y * 36 + seconds);
    return float4(at.x * 2 - 1, 1 - at.y * 2 + wave * 0.006, 0.5, 1);
}

float4 light(float4 position : SV_Position) : SV_Target
{
    float2 at = position.xy * scale * 0.025;
    return float4(float3(0.04, 0.6, 0.65) * (0.5 + 0.5 * sin(at.x + seconds) * cos(at.y)), 1);
}

float4 reads(float4 position : SV_Position) : SV_Target
{
    uint2 at = uint2(position.xy) + uint(seconds * 127);
    float3 color = 0;
    [unroll] for (uint i = 0; i < 16; ++i)
    {
        at = (at * uint2(1664525, 22695477) + uint2(1013904223, 1)) & 4095;
        color += work.Load(int3(at, 0)).rgb;
    }
    return float4(color / 16, 1);
}
";

struct Batch {
    query: ID3D11Query,
    work: GraphicsWork,
    draws: u32,
    since: Instant,
    /// Whether it also drew the small picture.
    preview: bool,
}

/// A small picture of the work, and a copy that the processor can read.
struct Preview {
    target: ID3D11Texture2D,
    view: ID3D11RenderTargetView,
    copy: ID3D11Texture2D,
    since: Instant,
    pixels: Option<Vec<u8>>,
}

pub struct GraphicsLoad {
    context: ID3D11DeviceContext,
    view: ID3D11RenderTargetView,
    preview: Preview,
    scene: ID3D11Buffer,
    shaders: [(ID3D11VertexShader, ID3D11PixelShader); 3],
    /// Not in use, oldest first.
    free: Vec<ID3D11Query>,
    queue: std::collections::VecDeque<Batch>,
    draws: u32,
}

impl GraphicsLoad {
    /// `id` is that of a `GpuSample`.
    pub fn new(id: &str) -> Result<Self, String> {
        let adapter = adapter(id).ok_or("The graphics adapter is not there any more.")?;
        // SAFETY: the adapter is one of this system.
        unsafe { Self::on(&adapter) }
            .map_err(|error| format!("The graphics adapter cannot run this test: {error}"))
    }

    /// # Safety
    /// None beyond that of COM calls: all objects are made here and used on one thread.
    unsafe fn on(adapter: &IDXGIAdapter1) -> windows::core::Result<Self> {
        let (mut device, mut context) = (None, None);
        // SAFETY: both results outlive the call. The other pointers are absent.
        unsafe {
            D3D11CreateDevice(
                adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                Default::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let (Some(device), Some(context)) = (device, context) else {
            return Err(Error::empty());
        };
        // Everything else on the screen goes first. Older drivers may refuse, and then it only draws less smoothly.
        if let Ok(shared) = device.cast::<IDXGIDevice>() {
            // SAFETY: a COM call on an owned device.
            let _ = unsafe { shared.SetGPUThreadPriority(-7) };
        }
        let mut picture = D3D11_TEXTURE2D_DESC {
            Width: WIDTH,
            Height: HEIGHT,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let (mut target, mut view) = (None, None);
        let (mut small, mut small_view, mut copy) = (None, None, None);
        let (mut texture, mut reads) = (None, None);
        let mut scene = None;
        let constants = D3D11_BUFFER_DESC {
            ByteWidth: 16,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            ..Default::default()
        };
        let noise = noise();
        let first = D3D11_SUBRESOURCE_DATA {
            pSysMem: noise.as_ptr().cast(),
            SysMemPitch: TEXTURE * 4,
            SysMemSlicePitch: 0,
        };
        // SAFETY: the descriptions and results outlive the calls, and `noise` has as many bytes as the texture.
        unsafe {
            device.CreateTexture2D(&picture, None, Some(&mut target))?;
            device.CreateRenderTargetView(
                &target.ok_or_else(Error::empty)?,
                None,
                Some(&mut view),
            )?;
            device.CreateBuffer(&constants, None, Some(&mut scene))?;
            [picture.Width, picture.Height] = PREVIEW;
            device.CreateTexture2D(&picture, None, Some(&mut small))?;
            let target = small.as_ref().ok_or_else(Error::empty)?;
            device.CreateRenderTargetView(target, None, Some(&mut small_view))?;
            picture.Usage = D3D11_USAGE_STAGING;
            picture.BindFlags = 0;
            picture.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            device.CreateTexture2D(&picture, None, Some(&mut copy))?;
            (picture.Width, picture.Height) = (TEXTURE, TEXTURE);
            picture.CPUAccessFlags = 0;
            picture.Usage = D3D11_USAGE_IMMUTABLE;
            picture.BindFlags = D3D11_BIND_SHADER_RESOURCE.0 as u32;
            device.CreateTexture2D(&picture, Some(&first), Some(&mut texture))?;
            device.CreateShaderResourceView(
                &texture.ok_or_else(Error::empty)?,
                None,
                Some(&mut reads),
            )?;
        }
        let shader = |vertex, pixel| -> windows::core::Result<_> {
            let (mut one, mut other) = (None, None);
            let (vertex, pixel) = (
                compile(vertex, s!("vs_4_0"))?,
                compile(pixel, s!("ps_4_0"))?,
            );
            // SAFETY: both were compiled for this kind of shader, and the results outlive the calls.
            unsafe {
                device.CreateVertexShader(code(&vertex), None, Some(&mut one))?;
                device.CreatePixelShader(code(&pixel), None, Some(&mut other))?;
            }
            one.zip(other).ok_or_else(Error::empty)
        };
        let shaders = [
            shader(c"whole", c"arithmetic")?,
            shader(c"grid", c"light")?,
            shader(c"whole", c"reads")?,
        ];
        let mut free = Vec::new();
        for _ in 0..QUEUE {
            let event = D3D11_QUERY_DESC {
                Query: D3D11_QUERY_EVENT,
                MiscFlags: 0,
            };
            let mut query = None;
            // SAFETY: the description and the result outlive the call.
            unsafe { device.CreateQuery(&event, Some(&mut query)) }?;
            free.extend(query);
        }
        let view: ID3D11RenderTargetView = view.ok_or_else(Error::empty)?;
        // SAFETY: all objects belong to this device, which keeps those that it uses.
        unsafe {
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetConstantBuffers(0, Some(&[scene.clone()]));
            context.PSSetConstantBuffers(0, Some(&[scene.clone()]));
            context.PSSetShaderResources(0, Some(&[reads]));
        }
        let load = Self {
            context,
            view,
            preview: Preview {
                target: small.ok_or_else(Error::empty)?,
                view: small_view.ok_or_else(Error::empty)?,
                copy: copy.ok_or_else(Error::empty)?,
                since: Instant::now(),
                pixels: None,
            },
            scene: scene.ok_or_else(Error::empty)?,
            shaders,
            free,
            queue: Default::default(),
            draws: 1,
        };
        load.draw_into(&load.view, [WIDTH, HEIGHT]);
        Ok(load)
    }

    fn draw_into(&self, view: &ID3D11RenderTargetView, [width, height]: [u32; 2]) {
        let area = D3D11_VIEWPORT {
            Width: width as f32,
            Height: height as f32,
            MaxDepth: 1.0,
            ..Default::default()
        };
        // SAFETY: the view belongs to the device of the context, which keeps it. The area outlives the call.
        unsafe {
            self.context
                .OMSetRenderTargets(Some(&[Some(view.clone())]), None);
            self.context.RSSetViewports(Some(&[area]));
        }
    }

    /// The newest small picture of what it draws, once: [`PREVIEW`] pixels with red, green, blue and alpha.
    pub fn picture(&mut self) -> Option<Vec<u8>> {
        self.preview.pixels.take()
    }

    /// Reads the small picture, after the work that drew it is finished.
    fn read_preview(&mut self) {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        let copy = &self.preview.copy;
        // SAFETY: the texture can be read by the processor, and the result outlives the call.
        let ready = unsafe {
            self.context
                .Map(copy, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        };
        // Without it the test goes on, and only shows no picture.
        if ready.is_err() {
            return;
        }
        let [width, height] = PREVIEW.map(|side| side as usize);
        let mut pixels = Vec::with_capacity(width * height * 4);
        for row in 0..height {
            // SAFETY: the texture has this many rows, each `RowPitch` bytes after the last one and with four bytes a
            // pixel. It stays mapped until all are copied.
            pixels.extend_from_slice(unsafe {
                let start = mapped
                    .pData
                    .cast::<u8>()
                    .add(row * mapped.RowPitch as usize);
                std::slice::from_raw_parts(start, width * 4)
            });
        }
        // SAFETY: it was mapped above, and nothing points into it any more.
        unsafe { self.context.Unmap(copy, 0) };
        self.preview.pixels = Some(pixels);
    }

    /// Hands the adapter more work, and waits while it has enough. Returns the pixels of finished work.
    pub fn draw(
        &mut self,
        work: GraphicsWork,
        seconds: f32,
    ) -> Result<Option<(GraphicsWork, u64)>, String> {
        let mut finished = None;
        if self.free.is_empty()
            && let Some(batch) = self.queue.pop_front()
        {
            self.wait(&batch)?;
            finished = Some((batch.work, u64::from(batch.draws * WIDTH * HEIGHT)));
            // Long enough to keep the adapter busy between two looks, short enough for windows to be drawn in between.
            if batch.draws == self.draws {
                match batch.since.elapsed().as_millis() {
                    0..10 => self.draws = (self.draws * 2).min(MOST_DRAWS),
                    45.. => self.draws = (self.draws / 2).max(1),
                    _ => {}
                }
            }
            if batch.preview {
                self.read_preview();
            }
            self.free.push(batch.query);
        }
        // One at a time, because there is only one copy.
        let preview = self.preview.since.elapsed() >= PREVIEW_EVERY
            && !self.queue.iter().any(|batch| batch.preview);
        let Some(query) = self.free.pop() else {
            return Err("The graphics adapter takes no work.".into());
        };
        let (vertex, pixel) = &self.shaders[work as usize];
        let vertices = if work == GraphicsWork::Geometry {
            TRIANGLES * 3
        } else {
            3
        };
        let scene = |scale: f32| [seconds, scale, 0.0, 0.0];
        let (large, small) = (scene(1.0), scene(WIDTH as f32 / PREVIEW[0] as f32));
        // SAFETY: both scenes have the 16 bytes of the buffer, and all objects belong to this device.
        unsafe {
            let set = |scene: &[f32; 4]| {
                let from = scene.as_ptr().cast::<c_void>();
                self.context
                    .UpdateSubresource(&self.scene, 0, None, from, 0, 0);
            };
            set(&large);
            self.context.VSSetShader(vertex, None);
            self.context.PSSetShader(pixel, None);
            for _ in 0..self.draws {
                self.context.Draw(vertices, 0);
            }
            if preview {
                set(&small);
                self.draw_into(&self.preview.view, PREVIEW);
                self.context.Draw(vertices, 0);
                self.context
                    .CopyResource(&self.preview.copy, &self.preview.target);
                self.draw_into(&self.view, [WIDTH, HEIGHT]);
            }
            self.context.End(&query);
            self.context.Flush();
        }
        if preview {
            self.preview.since = Instant::now();
        }
        self.queue.push_back(Batch {
            preview,
            query,
            work,
            draws: self.draws,
            since: Instant::now(),
        });
        Ok(finished)
    }

    fn wait(&self, batch: &Batch) -> Result<(), String> {
        let started = Instant::now();
        loop {
            let mut done = 0_i32;
            // SAFETY: an event query answers with a BOOL, which is what `done` has room for.
            let answer = unsafe {
                self.context.GetData(
                    &batch.query,
                    Some((&raw mut done).cast()),
                    size_of_val(&done) as u32,
                    0,
                )
            };
            answer.map_err(|error| format!("The graphics driver stopped: {error}"))?;
            if done != 0 {
                return Ok(());
            }
            if started.elapsed() > HUNG {
                return Err("The graphics adapter does not answer.".into());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn adapter(id: &str) -> Option<IDXGIAdapter1> {
    // SAFETY: has no preconditions; the interface type fixes the returned pointer's type.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    (0..)
        // SAFETY: a COM call on an owned factory. An index past the last adapter returns an error.
        .map_while(|index| unsafe { factory.EnumAdapters1(index) }.ok())
        .find(|adapter| {
            // SAFETY: a COM call on an adapter this closure borrows.
            let about = unsafe { adapter.GetDesc1() };
            about.is_ok_and(|about| super::gpu::id(about.AdapterLuid) == id)
        })
}

fn compile(entry: &CStr, kind: PCSTR) -> windows::core::Result<ID3DBlob> {
    let mut code = None;
    // SAFETY: the source is as long as told, the names end with a zero, and the result outlives the call.
    unsafe {
        D3DCompile(
            SHADERS.as_ptr().cast(),
            SHADERS.len(),
            None,
            None,
            None,
            PCSTR(entry.as_ptr().cast()),
            kind,
            0,
            0,
            &mut code,
            None,
        )?;
    }
    code.ok_or_else(Error::empty)
}

fn code(blob: &ID3DBlob) -> &[u8] {
    // SAFETY: the blob owns this many bytes, does not change, and outlives the slice.
    unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
    }
}

/// Something that no adapter can store smaller.
fn noise() -> Vec<u32> {
    let mut value = 0x1234_5678_u32;
    let next = || {
        value = value.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        value | 0xff00_0000
    };
    std::iter::repeat_with(next)
        .take((TEXTURE * TEXTURE) as usize)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adapters_finish_every_kind_of_work() {
        // SAFETY: has no preconditions.
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.unwrap();
        // The first one, which on a machine without a graphics card is the one that Windows computes itself.
        // SAFETY: a COM call on an owned factory.
        let adapter = unsafe { factory.EnumAdapters1(0) }.unwrap();
        // SAFETY: the adapter is one of this system.
        let mut load = unsafe { GraphicsLoad::on(&adapter) }.unwrap();
        for work in GraphicsWork::ALL {
            let mut pixels = 0;
            load.preview.since = Instant::now() - PREVIEW_EVERY;
            for _ in 0..=2 * QUEUE {
                let finished = load.draw(work, 1.0).unwrap();
                pixels += finished.map_or(0, |(_, pixels)| pixels);
            }
            assert!(pixels > 0, "{work:?}");
            assert_eq!(load.queue.len(), QUEUE);
            let picture = load.picture().unwrap();
            assert_eq!(picture.len() as u32, PREVIEW[0] * PREVIEW[1] * 4);
            assert!(picture.chunks(4).all(|pixel| pixel[3] == 255));
            assert!(picture.chunks(4).any(|pixel| pixel[..3] != picture[..3]));
        }
    }

    #[test]
    fn an_adapter_that_is_not_there_is_reported() {
        assert!(GraphicsLoad::new("00000000-00000000").is_err());
    }
}
