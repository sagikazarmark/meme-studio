//! The canvas: the base image as an `<img>`, one small `<canvas>` per text
//! layer covering only that layer's region, and DOM boxes with handles for
//! selecting, moving, resizing and rotating layers.
//!
//! Layers are rasterized in wasm at display size × devicePixelRatio (capped
//! at 2) and only when their text box or the stage size changes.

use crate::base::BaseView;
use crate::editor::{LayerView, Renderer, caption_name, geometry};
use crate::guides::GuideOverlay;
use crate::selection::{Selection, toggle};
use crate::state::{Data, use_app};
use crate::web;
use dioxus::prelude::*;
use imgpipe::overlay::{HAlign, VAlign};
use meme_engine::Rect;
use meme_engine::guides::{Guide, GuideSettings};
use meme_engine::render::{rasterize, region};
use meme_engine::{Base, Editor, Group, MemeDoc, edit, selection};
use std::hash::{Hash, Hasher};

/// Highest device pixel ratio the preview renders at (Phase 0 measurements).
const MAX_DPR: f64 = 2.0;
/// Pointer travel (CSS px) below which a press counts as a tap.
const TAP_SLOP: f64 = 6.0;
/// Rotation snaps to these angles within this many degrees.
const SNAP_DEG: f32 = 4.0;
/// Smallest box side while resizing, CSS px.
const MIN_BOX_PX: f64 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum DragKind {
    Move,
    Resize,
    Rotate,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    id: u32,
    kind: DragKind,
    /// Pointer at the start, client px.
    start: (f64, f64),
    /// Box centre, client px (resize and rotate).
    center: (f64, f64),
    origin: Rect,
    rect: Rect,
    initial_rotation: f32,
    rotation: f32,
    moved: bool,
    last: (f64, f64),
    zoom: f32,
    matches: [Option<Guide>; 2],
}

/// `v` rotated by `-deg` (client space → the box's own axes).
fn unrotate(v: (f64, f64), deg: f32) -> (f64, f64) {
    let (s, c) = (-(deg as f64)).to_radians().sin_cos();
    (v.0 * c - v.1 * s, v.0 * s + v.1 * c)
}

impl Drag {
    fn delta(self) -> [f32; 2] {
        [self.rect[0] - self.origin[0], self.rect[1] - self.origin[1]]
    }

    fn update(&mut self, p: (f64, f64), stage: (f64, f64), magnet: bool) {
        self.last = p;
        self.matches = [None; 2];
        let (sw, sh) = (stage.0.max(1.0), stage.1.max(1.0));
        let (dx, dy) = (p.0 - self.start.0, p.1 - self.start.1);
        if dx.hypot(dy) > TAP_SLOP {
            self.moved = true;
        }
        let [x, y, w, h] = self.origin;
        match self.kind {
            DragKind::Move => {
                let nx = (x as f64 + dx / sw).clamp(0.0, 1.0 - w as f64);
                let ny = (y as f64 + dy / sh).clamp(0.0, 1.0 - h as f64);
                self.rect = [nx as f32, ny as f32, w, h];
            }
            DragKind::Resize => {
                // The box grows symmetrically around its centre, following
                // the pointer's travel along the box's own axes.
                let now = unrotate((p.0 - self.center.0, p.1 - self.center.1), self.rotation);
                let then = unrotate(
                    (self.start.0 - self.center.0, self.start.1 - self.center.1),
                    self.rotation,
                );
                let half_w =
                    (w as f64 * sw / 2.0 + now.0.abs() - then.0.abs()).max(MIN_BOX_PX / 2.0);
                let half_h =
                    (h as f64 * sh / 2.0 + now.1.abs() - then.1.abs()).max(MIN_BOX_PX / 2.0);
                let (nw, nh) = ((2.0 * half_w / sw).min(1.0), (2.0 * half_h / sh).min(1.0));
                let (cx, cy) = (x as f64 + w as f64 / 2.0, y as f64 + h as f64 / 2.0);
                self.rect = [
                    (cx - nw / 2.0) as f32,
                    (cy - nh / 2.0) as f32,
                    nw as f32,
                    nh as f32,
                ];
            }
            DragKind::Rotate => {
                // Use the change in angle, so grabbing either side of the
                // box (or the edge of the touch target) doesn't cause a jump.
                let angle = |(x, y): (f64, f64)| (y - self.center.1).atan2(x - self.center.0);
                let delta = (angle(p) - angle(self.start)).to_degrees();
                let mut deg = edit::normalize_angle(self.initial_rotation + delta as f32);
                for snap in [-180.0, -90.0, 0.0, 90.0, 180.0] {
                    if magnet && (deg - snap).abs() < SNAP_DEG {
                        deg = snap;
                    }
                }
                self.rotation = deg;
            }
        }
    }
}

/// Place handles in stage pixels relative to the box centre. The stage
/// gutter accommodates the hit area, so only the centres need to fit.
fn handle_styles(rect: Rect, rotation: f32, (sw, sh): (f64, f64)) -> (Vec<String>, String) {
    let [x, y, w, h] = rect.map(f64::from);
    let (hw, hh) = (w * sw / 2.0, h * sh / 2.0);
    let (cx, cy) = (x * sw + hw, y * sh + hh);
    let bounds = |(x, y): (f64, f64)| (x.clamp(-cx, sw - cx), y.clamp(-cy, sh - cy));
    let project = |x, y| unrotate((x, y), -rotation);
    let style =
        |(x, y): (f64, f64), angle: f32| format!("--x: {x}px; --y: {y}px; --angle: {angle}deg;");

    // Prefer the usual top stem. Flip it if the other side has more
    // clearance, shortening it for boxes that span the whole canvas.
    let stem = hh + 32.0;
    let room = |(dx, dy): (f64, f64)| {
        let mut scale: f64 = 1.0;
        if dx != 0.0 {
            scale = scale.min((if dx < 0.0 { -cx } else { sw - cx }) / dx);
        }
        if dy != 0.0 {
            scale = scale.min((if dy < 0.0 { -cy } else { sh - cy }) / dy);
        }
        scale.max(0.0)
    };
    let above = room(project(0.0, -stem));
    let below = room(project(0.0, stem));
    let side = if above >= below { -1.0 } else { 1.0 };
    let distance = stem * above.max(below);
    let knob = project(0.0, side * distance);
    let angle = if side < 0.0 {
        rotation
    } else {
        rotation + 180.0
    };
    let rotate = format!(
        "{} --stem: {}px;",
        style(knob, angle),
        (distance - hh).max(0.0)
    );

    // Keep distinct, reachable targets even on small or rotated boxes.
    let corners = [(hw, hh), (-hw, hh), (hw, -hh), (-hw, -hh)];
    let mut targets = vec![knob];
    let mut handles = Vec::new();
    for (x, y) in corners {
        let p = project(x, y);
        if bounds(p) == p && targets.iter().all(|q| (p.0 - q.0).hypot(p.1 - q.1) >= 44.0) {
            targets.push(p);
            handles.push(style(p, rotation));
        }
    }
    if handles.is_empty() {
        handles.push(style(bounds(project(hw, hh)), rotation));
    }
    (handles, rotate)
}

// While typing, the browser provides text selection, composition and a caret.
// Match the renderer's fitted size (canonical height 1000), font stack and ink.
fn inline_style(view: &LayerView, height: f32) -> String {
    let tb = &view.tb;
    let font = tb
        .fonts
        .iter()
        .map(|id| format!("'caption-{id}'"))
        .collect::<Vec<_>>()
        .join(",");
    let lines = view.layout.lines.len().max(1) as f32;
    // The engine fits ink, whereas a textarea scrolls by full line boxes
    // plus the font's descent. Leave room for both and the selection border.
    let available = (tb.rect[3] * height - 5.0).max(1.0);
    let size = (view.layout.size * height / 1000.0)
        .min(available / (lines * tb.line_height + 0.22))
        .max(1.0);
    let space = (available - lines * size * tb.line_height).max(0.0);
    let top = match tb.valign {
        VAlign::Top => 0.0,
        VAlign::Bottom => space,
        _ => (space / 2.0).min((space - 0.18 * size).max(0.0)),
    };
    let align = match tb.align {
        HAlign::Left => "left",
        HAlign::Right => "right",
        _ => "center",
    };
    let casing = if tb.uppercase { "uppercase" } else { "none" };
    let color = |imgpipe::Color([r, g, b, a])| format!("#{r:02x}{g:02x}{b:02x}{a:02x}");
    let (stroke, outline) = tb
        .stroke
        .map(|s| (2.0 * s.width, color(s.color)))
        .unwrap_or((0.0, "transparent".into()));
    format!(
        "font-family:{font},sans-serif; font-size:{size}px; line-height:{}; text-align:{align}; \
         text-transform:{casing}; padding-top:{top}px; color:{}; -webkit-text-stroke:{stroke}em {outline};",
        tb.line_height,
        color(tb.fill),
    )
}

fn pct(v: f32) -> String {
    format!("{:.4}%", v * 100.0)
}

fn layer_key(v: &LayerView, height: u32) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    format!("{:?}", v.tb).hash(&mut h);
    height.hash(&mut h);
    format!("{:x}", h.finish())
}

/// Rasterizes and paints the layers whose box or resolution changed since
/// the last paint.
fn paint_layers(
    prefix: &str,
    views: &[LayerView],
    aspect: f32,
    canvas_h: u32,
    fonts: &imgpipe::overlay::FontRegistry,
    renderer: &Renderer,
) -> bool {
    if canvas_h == 0 {
        return false;
    }
    let mut r = renderer.0.borrow_mut();
    for v in views {
        let id = format!("{prefix}-{}", v.id);
        let key = layer_key(v, canvas_h);
        if web::layer_key(&id).as_deref() == Some(key.as_str()) {
            continue;
        }
        let painted = match rasterize(&mut r, fonts, &v.tb, &v.layout, aspect, canvas_h) {
            Some(px) => web::paint_layer(&id, px.rect.width, px.rect.height, &px.rgba, &key),
            None => web::paint_layer(&id, 0, 0, &[], &key),
        };
        if !painted {
            return false;
        }
    }
    true
}

/// The inline style placing a layer's canvas over its region, shifted by
/// `shift` CSS px. Every branch sets the same properties: Dioxus does not
/// reset inline style properties a new value leaves out.
fn layer_style(v: &LayerView, aspect: f32, canvas_h: u32, shift: (f64, f64)) -> String {
    let r = (canvas_h > 0)
        .then(|| region(&v.tb, &v.layout, aspect, canvas_h))
        .flatten();
    let cw = meme_engine::render::canvas_width(aspect, canvas_h).max(1) as f32;
    let ch = canvas_h.max(1) as f32;
    match r {
        Some(r) => format!(
            "display: block; left: {}; top: {}; width: {}; height: {}; transform: translate({}px, {}px);",
            pct(r.x as f32 / cw),
            pct(r.y as f32 / ch),
            pct(r.width as f32 / cw),
            pct(r.height as f32 / ch),
            shift.0,
            shift.1,
        ),
        None => "display: none; left: 0; top: 0; width: 0; height: 0; transform: none;".to_owned(),
    }
}

/// Mount the image and text canvases only while the card is in view. This
/// also bounds the number of decoded uploads and bitmaps in a long list.
#[component]
pub fn DraftPreview(data: Data, doc: MemeDoc, id: String) -> Element {
    let mut visible = use_signal(|| false);
    rsx! {
        div {
            class: "draft-preview",
            onvisible: move |event| visible.set(event.is_intersecting().unwrap_or(true)),
            if visible() {
                Composition { data, doc, id }
            }
        }
    }
}

#[component]
fn Composition(data: Data, doc: MemeDoc, id: String) -> Element {
    let app = use_app();
    let renderer = use_context::<Renderer>();
    let mut failed = use_signal(|| false);
    let image = use_resource({
        let upload = doc.upload_id().map(str::to_owned);
        move || {
            let upload = upload.clone();
            async move {
                match upload {
                    Some(blob) => web::drafts::image_url(&blob).await.ok().flatten(),
                    None => None,
                }
            }
        }
    });
    let unavailable = || rsx! { span { class: "muted", "Preview unavailable" } };
    if failed() {
        return unavailable();
    }
    let fonts = app.fonts.read();
    let fonts = match &*fonts {
        Some(Some(Ok(fonts))) => fonts,
        Some(Some(Err(_))) => return unavailable(),
        _ => return rsx! {},
    };
    let (size, url) = match &doc.base {
        Base::Template { id } => {
            let Some(t) = data.template(id) else {
                return unavailable();
            };
            (t.size, Some(data.url(&t.images.thumb)))
        }
        Base::Upload { size, .. } => match &*image.read() {
            Some(Some(url)) => (*size, Some(url.clone())),
            Some(None) => return unavailable(),
            None => return rsx! {},
        },
        Base::Blank { size, .. } => (*size, None),
    };
    let g = geometry(&doc, size);
    let aspect = g.aspect();
    if !aspect.is_finite() || aspect <= 0.0 || aspect > 4096.0 {
        return unavailable();
    }
    let height = (360.0 / aspect.max(1.0)).round().max(1.0) as u32;
    let [x, y, w, h] = g.base_rect().map(pct);
    let color = doc.canvas.color.to_string();
    let views = doc
        .text_layers()
        .filter(|layer| !layer.text.trim().is_empty())
        .map(|layer| {
            LayerView::layout(
                &doc,
                layer,
                &data,
                aspect,
                fonts,
                &mut renderer.0.borrow_mut(),
            )
        })
        .collect::<Option<Vec<_>>>();
    let Some(views) = views else {
        return unavailable();
    };
    let prefix = format!("preview-{id}");
    let layers = rsx! {
        for v in &views {
            canvas {
                key: "{v.id}", id: "{prefix}-{v.id}",
                style: layer_style(v, aspect, height, (0.0, 0.0)),
            }
        }
    };
    let fonts = fonts.clone();
    rsx! {
        div {
            class: "composition pointer-events-none relative overflow-hidden", aria_hidden: "true",
            style: "aspect-ratio: {aspect}; --aspect: {aspect}; background: {color};",
            onmounted: move |_| {
                if !paint_layers(&prefix, &views, aspect, height, &fonts, &renderer) {
                    failed.set(true);
                }
            },
            if let Some(src) = url {
                img {
                    src, alt: "", decoding: "async",
                    style: "left: {x}; top: {y}; width: {w}; height: {h};",
                    onerror: move |_| failed.set(true),
                }
            }
            {layers}
        }
    }
}

#[component]
pub fn Stage(
    guides: Signal<GuideSettings>,
    base: BaseView,
    image: Option<String>,
    on_image_error: EventHandler,
    editor: Signal<Editor>,
    views: Memo<Vec<LayerView>>,
    selected: Signal<Option<u32>>,
    selection: Selection,
    on_tap: EventHandler<u32>,
) -> Element {
    let app = use_app();
    let renderer = use_context::<Renderer>();
    let mut size = use_signal(|| (0.0f64, 0.0f64));
    let mut drag = use_signal(|| None::<Drag>);
    let mut inline = use_signal(|| None::<u32>);
    let dpr = web::device_pixel_ratio().clamp(1.0, MAX_DPR);
    let base_size = base.size;

    let doc = editor.read().doc().clone();
    let g = geometry(&doc, base_size);
    let aspect = g.aspect();
    let canvas_h = (size().1 * dpr).round() as u32;

    // Rasterize layers whose box or resolution changed since the last paint.
    use_effect({
        let renderer = renderer.clone();
        move || {
            let views = views.read();
            let canvas_h = (size().1 * dpr).round() as u32;
            let aspect = geometry(editor.read().doc(), base_size).aspect();
            let Some(Some(Ok(fonts))) = &*app.fonts.read() else {
                return;
            };
            paint_layers("layer", &views, aspect, canvas_h, fonts, &renderer);
        }
    });

    let stage_size = size();
    let live = drag();
    let selecting = selection.read().is_some();
    let mut finish = move |commit: bool| {
        let Some(d) = drag() else { return };
        drag.set(None);
        if !commit {
            return;
        }
        if let Some(ids) = selection() {
            if d.moved {
                editor
                    .write()
                    .edit(None, |doc| selection::translate(doc, &ids, d.delta()));
            } else {
                toggle(selection, d.id);
            }
        } else if d.moved {
            editor
                .write()
                .edit(None, |doc| edit::set_rect(doc, d.id, d.rect, d.rotation));
        } else if d.kind == DragKind::Move {
            on_tap.call(d.id);
        }
    };
    let mut track = move |p: (f64, f64), bypass: bool| {
        if let Some(mut d) = drag() {
            let magnet = guides().snapping && !bypass;
            let (w, h) = size();
            d.update(p, (w, h), magnet);
            if let Some(ids) = selection() {
                let [dx, dy] = selection::translation(editor.peek().doc(), &ids, d.delta());
                d.rect[0] = d.origin[0] + dx;
                d.rect[1] = d.origin[1] + dy;
            } else if magnet && d.kind == DragKind::Move && d.moved {
                d.matches = guides().snap(
                    editor.peek().doc(),
                    d.id,
                    &mut d.rect,
                    g.base_rect(),
                    [w as f32 * d.zoom, h as f32 * d.zoom],
                );
            }
            drag.set(Some(d));
        }
    };
    let pointer_move = move |e: PointerEvent| {
        let p = e.client_coordinates();
        track((p.x, p.y), e.modifiers().alt());
    };
    let [bx, by, bw, bh] = g.base_rect();
    let background = doc.canvas.color.to_string();

    rsx! {
        div { class: "stage-wrap flex justify-center overflow-clip p-6",
            div {
                class: "stage relative select-none",
                style: "aspect-ratio: {aspect}; --aspect: {aspect}; background: {background};",
                onresize: move |e| {
                    if let Ok(s) = e.get_content_box_size() {
                        size.set((s.width, s.height));
                    }
                },
                if let Some(src) = image {
                    img {
                        class: "base pointer-events-none absolute object-fill",
                        src: "{src}",
                        onerror: move |_| on_image_error.call(()),
                        alt: "{base.name}",
                        draggable: "false",
                        style: "left: {pct(bx)}; top: {pct(by)}; width: {pct(bw)}; height: {pct(bh)};",
                    }
                }
                for v in views.read().iter() {
                    {
                        // While moving, the cached bitmap follows the pointer.
                        let shift = match live {
                            Some(d) if d.kind == DragKind::Move && (d.id == v.id || selection.read().as_ref().is_some_and(|ids| ids.contains(&v.id))) => {
                                let [dx, dy] = d.delta();
                                (dx as f64 * stage_size.0, dy as f64 * stage_size.1)
                            }
                            _ => (0.0, 0.0),
                        };
                        let style = layer_style(v, aspect, canvas_h, shift);
                        rsx! {
                            canvas {
                                key: "{v.id}", id: "layer-{v.id}",
                                class: "text-layer pointer-events-none absolute",
                                class: if inline() == Some(v.id) { "typing invisible" },
                                style: "{style}"
                            }
                        }
                    }
                }
                GuideOverlay {
                    editor, settings: guides, size: stage_size,
                    matches: live.map_or([None; 2], |d| d.matches),
                }
                for (n, l) in doc.text_layers().enumerate() {
                    {
                        let id = l.id;
                        let locked = l.locked;
                        let picked = !locked && selection.read().as_ref().is_some_and(|ids| ids.contains(&id));
                        let (rect, rotation) = match live {
                            Some(d) if picked => {
                                let [dx, dy] = d.delta();
                                let [x, y, w, h] = l.rect;
                                ([x + dx, y + dy, w, h], l.rotation_deg)
                            }
                            Some(d) if d.id == id => (d.rect, d.rotation),
                            _ => (l.rect, l.rotation_deg),
                        };
                        let layouts = views.read();
                        let view = layouts.iter().find(|v| v.id == id);
                        let overflow = view.is_some_and(|v| v.layout.overflow);
                        let style = view.map(|v| inline_style(v, stage_size.1 as f32)).unwrap_or_default();
                        let is_selected = picked || (!selecting && selected() == Some(id));
                        let class = format!(
                            "hit{}{}{}{}",
                            if is_selected { " selected" } else { "" },
                            if overflow { " overflow" } else { "" },
                            if selecting || l.text.trim().is_empty() { " empty" } else { "" },
                            if locked { " locked" } else { "" },
                        );
                        let text = if l.text.trim().is_empty() { "empty" } else { &l.text };
                        let name = caption_name(l, n + 1, &doc);
                        let mut start = move |e: PointerEvent, kind: DragKind| {
                            e.stop_propagation();
                            e.prevent_default();
                            if locked {
                                if !selecting {
                                    web::focus_without_scroll(&format!("text-settings-{id}"));
                                    web::scroll_to_field(id);
                                }
                                return;
                            }
                            if e.modifiers().shift() || (selecting && !picked) {
                                let previous = selected();
                                web::focus_box(id);
                                if !selecting && let Some(other) = previous && other != id
                                    && editor.peek().doc().text_layer(other).is_some_and(|l| !l.locked)
                                {
                                    toggle(selection, other);
                                }
                                toggle(selection, id);
                                return;
                            }
                            web::focus_box(id);
                            let p = e.client_coordinates();
                            let center = web::element_center(&format!("hit-{id}"));
                            let Some(layer) = editor.read().doc().text_layer(id).cloned() else { return };
                            if !selecting { selected.set(Some(id)); }
                            drag.set(Some(Drag {
                                id,
                                kind,
                                start: (p.x, p.y),
                                center: (center[0], center[1]),
                                origin: layer.rect,
                                rect: layer.rect,
                                initial_rotation: layer.rotation_deg,
                                rotation: layer.rotation_deg,
                                moved: false,
                                last: (p.x, p.y),
                                zoom: web::viewport_scale(),
                                matches: [None; 2],
                            }));
                        };
                        rsx! {
                            div {
                                key: "hit-{id}",
                                id: "hit-{id}",
                                "data-caption": "{id}",
                                class: "{class}",
                                style: "left: {pct(rect[0])}; top: {pct(rect[1])}; width: {pct(rect[2])}; height: {pct(rect[3])}; --rotation: {rotation}deg; transform: rotate({rotation}deg);",
                                tabindex: "0",
                                role: "group",
                                aria_label: if locked { "{name} (locked): {text}" } else { "{name}: {text}" },
                                aria_describedby: "box-shortcuts",
                                onpointerdown: move |e| start(e, DragKind::Move),
                                onpointermove: pointer_move,
                                onpointerup: move |_| finish(true),
                                onpointercancel: move |_| finish(false),
                                onfocus: move |_| {
                                    if !selecting { selected.set(Some(id)); }
                                },
                                onkeydown: move |e| {
                                    if let Some(d) = drag() {
                                        match e.key() {
                                            Key::Alt => track(d.last, true),
                                            Key::Escape => finish(false),
                                            _ => {}
                                        }
                                        return;
                                    }
                                    let mods = e.modifiers();
                                    if mods.alt() || mods.meta() {
                                        return;
                                    }
                                    if locked { return; }
                                    if let Some(ids) = selection() {
                                        let step = if mods.shift() { 0.05 } else { 0.01 };
                                        if e.key() == Key::Enter || e.key() == Key::Character(" ".into()) {
                                            e.prevent_default();
                                            toggle(selection, id);
                                            return;
                                        }
                                        let delta = match e.key() {
                                            Key::ArrowUp => [0.0, -step],
                                            Key::ArrowDown => [0.0, step],
                                            Key::ArrowLeft => [-step, 0.0],
                                            Key::ArrowRight => [step, 0.0],
                                            _ => return,
                                        };
                                        e.prevent_default();
                                        editor.write().edit(Some(Group::Nudge(id)), |doc| selection::translate(doc, &ids, delta));
                                        return;
                                    }
                                    let step = if mods.shift() { 5.0 } else { 1.0 };
                                    let (mut rect, mut angle) = (rect, rotation);
                                    let axis = if mods.ctrl() { 2 } else { 0 };
                                    let key = e.key();
                                    if !mods.ctrl() && (key == Key::Enter || key == Key::Character(" ".into())) {
                                        e.prevent_default();
                                        on_tap.call(id);
                                        return;
                                    }
                                    match key {
                                        Key::ArrowLeft => rect[axis] -= step / 100.0,
                                        Key::ArrowRight => rect[axis] += step / 100.0,
                                        Key::ArrowUp => rect[axis + 1] -= step / 100.0,
                                        Key::ArrowDown => rect[axis + 1] += step / 100.0,
                                        Key::Character(c) if !mods.ctrl() => match c.as_str() {
                                            "[" | "{" => angle -= step,
                                            "]" | "}" => angle += step,
                                            _ => return,
                                        },
                                        _ => return,
                                    };
                                    e.prevent_default();
                                    editor.write().edit(Some(Group::Nudge(id)), |doc| {
                                        edit::set_rect(doc, id, rect, angle);
                                    });
                                },
                                onkeyup: move |e| {
                                    if let Some(d) = drag() && e.key() == Key::Alt {
                                        track(d.last, false);
                                    }
                                    editor.write().end_group();
                                },
                                onblur: move |_| editor.write().end_group(),
                                textarea {
                                    id: "inline-{id}", class: "inline-caption",
                                    aria_label: "Edit {name} on image",
                                    aria_describedby: "field-status-{id}",
                                    aria_invalid: overflow,
                                    lang: l.lang.clone().or_else(|| doc.lang.clone()),
                                    style: "{style}", value: "{l.text}", rows: "1",
                                    disabled: selecting || locked,
                                    spellcheck: "false",
                                    onpointerdown: move |e| {
                                        if !e.modifiers().shift() { e.stop_propagation(); }
                                    },
                                    onfocus: move |_| {
                                        selected.set(Some(id));
                                        inline.set(Some(id));
                                    },
                                    oninput: move |e| {
                                        editor.write().edit(Some(Group::Typing(id)), |d| edit::set_text(d, id, &e.value()));
                                    },
                                    onkeydown: move |e| e.stop_propagation(),
                                    onkeyup: move |e| e.stop_propagation(),
                                    onblur: move |_| {
                                        inline.set(None);
                                        editor.write().end_group();
                                    },
                                }
                                div { class: "move-frame", aria_hidden: "true" }
                                if overflow {
                                    dioxus_icons::lucide::CircleAlert { class: "badge", size: 20, "aria-hidden": "true" }
                                }
                                if is_selected && !selecting && !locked {
                                    {
                                        let (resize, rotate) = handle_styles(rect, rotation, stage_size);
                                        rsx! {
                                            for (i, corner) in resize.iter().enumerate() {
                                                div {
                                                    key: "{i}", class: "handle resize",
                                                    style: "{corner}",
                                                    title: "Resize",
                                                    onpointerdown: move |e| start(e, DragKind::Resize),
                                                }
                                            }
                                            div {
                                                class: "handle rotate",
                                                style: "{rotate}",
                                                title: "Rotate",
                                                onpointerdown: move |e| start(e, DragKind::Rotate),
                                                dioxus_icons::lucide::RotateCcw { size: 13, "aria-hidden": "true" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if inline().is_some() {
            button {
                class: "inline-done", onpointerdown: move |e| e.prevent_default(),
                onclick: move |_| web::finish_caption(),
                "Done"
            }
        }
        // Mouse pointers are not captured implicitly: catch their moves anywhere.
        if live.is_some() {
            div {
                class: "drag-capture fixed inset-0 z-30 cursor-grabbing touch-none",
                onpointermove: pointer_move,
                onpointerup: move |_| finish(true),
                onpointercancel: move |_| finish(false),
            }
        }
    }
}
