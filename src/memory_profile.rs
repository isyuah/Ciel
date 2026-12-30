//! Compiled only for attribution runs. The default release uses the system allocator.
use crate::State;
use rune::render::residency::{OwnerResidency, ResidencyDetail, ResidencySample};
use rune::{GpuResourceKind, GpuResourceUsage, WindowHandle};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::BTreeMap};

#[global_allocator]
static ALLOCATOR: procwatch::alloc::Counting = procwatch::alloc::Counting::system();

// Profiling is restricted to Ciel's single native window. Sample Rune's last
// published frame on the UI thread, without scheduling any extra redraws.
#[derive(Default)]
struct GpuProfile {
    window: Option<WindowHandle>,
    last: Option<GpuResourceUsage>,
    residency: Option<ResidencySample>,
    peaks: [u64; GpuResourceKind::COUNT],
    peak_total: u64,
    samples: u64,
}

thread_local! {
    static GPU: RefCell<GpuProfile> = RefCell::default();
}

pub fn attach(window: &WindowHandle) {
    window.set_residency_detail(ResidencyDetail::LayerPools);
    GPU.with_borrow_mut(|gpu| gpu.window = Some(window.clone()));
    sample();
}

pub fn sample() {
    GPU.with_borrow_mut(|gpu| {
        let Some(window) = gpu.window.as_ref() else {
            return;
        };
        let Some(usage) = window.gpu_resource_usage() else {
            return;
        };
        gpu.peak_total = gpu.peak_total.max(usage.total().bytes);
        for (kind, entry) in usage.iter() {
            let peak = &mut gpu.peaks[kind.index()];
            *peak = (*peak).max(entry.bytes);
        }
        gpu.last = Some(usage);
        gpu.residency = window.residency_sample();
        gpu.samples += 1;
    });
}

fn breakdown(r: OwnerResidency) -> Value {
    json!({"allocated":r.allocated_bytes, "used":r.used_bytes, "count":r.allocations,
        "pinned":r.pinned_bytes, "evictable":r.evictable_bytes, "in_flight":r.in_flight_bytes})
}

fn gpu_report() -> Option<Value> {
    sample();
    GPU.with_borrow(|gpu| {
        let usage = gpu.last?;
        let kinds: BTreeMap<_, _> = usage
            .iter()
            .map(|(kind, entry)| {
                (
                    kind.as_str(),
                    json!({"bytes":entry.bytes,"count":entry.count,"peak":gpu.peaks[kind.index()]}),
                )
            })
            .collect();
        let owners = gpu.residency.map(|sample| {
            sample
                .residency()
                .iter()
                .filter(|(owner, _)| {
                    owner.domain() == rune::render::residency::MemoryDomain::GpuLogical
                })
                .map(|(owner, r)| (owner.as_str(), breakdown(r)))
                .collect::<BTreeMap<_, _>>()
        });
        let layers = gpu.residency.and_then(|s| s.layer_pools()).map(|pools| {
            pools
                .iter()
                .filter(|(_, r)| r.allocations > 0)
                .map(|(class, r)| (class.as_str(), breakdown(r)))
                .collect::<BTreeMap<_, _>>()
        });
        Some(
            json!({"samples":gpu.samples, "bytes":usage.total().bytes, "peak":gpu.peak_total,
            "textures":usage.texture_totals().bytes, "buffers":usage.buffer_totals().bytes,
            "kinds":kinds,"owners":owners,"layers":layers}),
        )
    })
}

pub fn report(state: Option<&State>) {
    let heap = procwatch::alloc::heap().expect("counting allocator installed");
    let images = rune::ImageCache::gpu_stats();
    let history: usize = state
        .into_iter()
        .flat_map(|s| s.sessions.iter())
        .map(|chat| chat.history.heap_bytes())
        .sum();
    let gauges: std::collections::BTreeMap<_, _> = procwatch::gauges()
        .into_iter()
        .filter(|(_, bytes)| *bytes > 0)
        .collect();
    let data = json!({
        "live": heap.live, "peak": heap.peak, "allocations": heap.allocations,
        "largest": heap.largest, "history": history, "gauges": gauges,
        "images_gpu": images.resident_bytes + images.tail_bytes + images.volatile_bytes,
        "atlas_gpu": images.unmanaged_bytes,
        "gpu": gpu_report(),
    });
    eprintln!("ciel-memory {data}");
}
