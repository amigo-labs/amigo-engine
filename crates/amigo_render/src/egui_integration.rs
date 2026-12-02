//! egui integration layer for the Amigo Engine renderer.
//!
//! Wraps `egui`, `egui-winit`, and `egui-wgpu` into a single `EguiRenderer`
//! that renders egui UI on top of the sprite pipeline. Gated behind the
//! `editor` feature flag.

pub use egui;
pub use egui_wgpu;
use egui_wgpu::ScreenDescriptor;
use tracing::info;

use crate::egui_theme::{self, ThemeMode};

/// A new egui context with the dark amigo theme: an editor that never picks a
/// theme is dark.
fn themed_context() -> egui::Context {
    let ctx = egui::Context::default();
    egui_theme::apply(&ctx, ThemeMode::Dark);
    ctx
}

/// Manages egui state, winit event translation, and wgpu rendering.
pub struct EguiRenderer {
    ctx: egui::Context,
    winit_state: egui_winit::State,
    wgpu_renderer: egui_wgpu::Renderer,
}

impl EguiRenderer {
    /// Create a new EguiRenderer.
    ///
    /// Call this once during engine initialization, after creating the wgpu
    /// device and window.
    pub fn new(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        window: &winit::window::Window,
    ) -> Self {
        let ctx = themed_context();

        let winit_state = egui_winit::State::new(
            ctx.clone(),
            egui::ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );

        let wgpu_renderer = egui_wgpu::Renderer::new(
            device,
            surface_format,
            egui_wgpu::RendererOptions {
                msaa_samples: 1,
                depth_stencil_format: None,
                dithering: false,
                ..Default::default()
            },
        );

        info!("egui editor overlay initialized");

        Self {
            ctx,
            winit_state,
            wgpu_renderer,
        }
    }

    /// The egui context. Pass this to your UI drawing code.
    pub fn context(&self) -> &egui::Context {
        &self.ctx
    }

    /// Forward a winit `WindowEvent` to egui. Returns `true` if egui consumed
    /// the event (i.e. the game should ignore it — e.g. mouse over an egui panel).
    pub fn handle_window_event(
        &mut self,
        window: &winit::window::Window,
        event: &winit::event::WindowEvent,
    ) -> bool {
        let response = self.winit_state.on_window_event(window, event);
        response.consumed
    }

    /// Returns `true` if the mouse pointer is over any egui area.
    pub fn wants_pointer_input(&self) -> bool {
        self.ctx.egui_wants_pointer_input()
    }

    /// Returns `true` if egui wants keyboard input (e.g. a text field is focused).
    pub fn wants_keyboard_input(&self) -> bool {
        self.ctx.egui_wants_keyboard_input()
    }

    /// Make one of the renderer's textures drawable in egui (nearest
    /// filtering, so pixel art stays sharp) and return its egui user-texture
    /// id. Register a texture once and keep the id.
    ///
    /// egui treats what it samples as gamma-encoded, so the texture is read
    /// through a view without the sRGB decode; through the sRGB view its
    /// colours would come out far too dark.
    pub fn register_texture(&mut self, device: &wgpu::Device, texture: &wgpu::Texture) -> u64 {
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("egui view of a sprite texture"),
            format: Some(wgpu::TextureFormat::Rgba8Unorm),
            ..Default::default()
        });
        match self
            .wgpu_renderer
            .register_native_texture(device, &view, wgpu::FilterMode::Nearest)
        {
            egui::TextureId::User(id) => id,
            // `register_native_texture` only hands out user ids.
            egui::TextureId::Managed(id) => id,
        }
    }

    /// Returns `true` while the user is typing into an egui text field, the
    /// only time keys belong to egui rather than to shortcuts.
    pub fn wants_text_input(&self) -> bool {
        typing_into_text_field(&self.ctx)
    }

    /// Run an egui frame and render it on top of the given surface view.
    ///
    /// `run_ui` receives the root `egui::Ui`, covering the whole window, and
    /// should draw all egui windows/panels into it. A separate command
    /// encoder is created and submitted for the egui overlay pass.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        window: &winit::window::Window,
        surface_view: &wgpu::TextureView,
        screen_descriptor: ScreenDescriptor,
        mut run_ui: impl FnMut(&mut egui::Ui),
    ) {
        let raw_input = self.winit_state.take_egui_input(window);
        let full_output = self.ctx.run_ui(raw_input, &mut run_ui);

        self.winit_state
            .handle_platform_output(window, full_output.platform_output);

        let tris = self
            .ctx
            .tessellate(full_output.shapes, full_output.pixels_per_point);

        for (id, image_deltas) in &full_output.textures_delta.set {
            for image_delta in image_deltas {
                self.wgpu_renderer
                    .update_texture(device, queue, *id, image_delta);
            }
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("egui_encoder"),
        });

        self.wgpu_renderer
            .update_buffers(device, queue, &mut encoder, &tris, &screen_descriptor);

        {
            let render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui_render_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: surface_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load, // preserve sprite output underneath
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            // egui-wgpu requires RenderPass<'static>; forget_lifetime()
            // converts from the encoder-borrowing lifetime.
            let mut render_pass = render_pass.forget_lifetime();

            self.wgpu_renderer
                .render(&mut render_pass, &tris, &screen_descriptor);
        }

        queue.submit(std::iter::once(encoder.finish()));

        release_textures(full_output.textures_delta, |id| {
            self.wgpu_renderer.free_texture(&id);
        });
    }
}

/// Whether keys are being typed into a text field.
///
/// Not `egui_wants_keyboard_input`: that is true for any focused widget, and
/// Tab focuses the first button it finds.
fn typing_into_text_field(ctx: &egui::Context) -> bool {
    ctx.text_edit_focused()
}

/// Finish a frame's texture changes: free what egui released, then empty the
/// delta.
///
/// The uploads in `delta.set` are applied before the render pass; this runs
/// after it. egui asserts in debug builds that a `TexturesDelta` is empty
/// when it is dropped, so the delta is cleared once both halves are handled.
fn release_textures(mut delta: egui::TexturesDelta, mut free: impl FnMut(egui::TextureId)) {
    for id in &delta.free {
        free(*id);
    }
    delta.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    // AC-09. `EguiRenderer::new` needs a GPU device; the context it creates
    // does not.
    // Regression: Tab moves egui's focus onto the first widget, and a focused
    // button counted as "egui wants the keyboard", so one Tab press ended every
    // editor shortcut. Only a focused text field takes keys.
    #[test]
    fn a_focused_button_does_not_count_as_typing() {
        let ctx = themed_context();
        let mut text = String::from("tiles");
        let mut field = None;
        let mut frame = |events: Vec<egui::Event>, focus_field: bool| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let _ = ui.button("Paint");
                let response = ui.text_edit_singleline(&mut text);
                if focus_field {
                    response.request_focus();
                }
                field = Some(response.id);
            });
            output.textures_delta.clear();
        };
        let tab = |pressed| egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };

        frame(vec![], false);
        assert!(!typing_into_text_field(&ctx), "nothing is focused yet");

        frame(vec![tab(true), tab(false)], false);
        frame(vec![], false);
        assert!(
            ctx.egui_wants_keyboard_input(),
            "Tab put the focus on the button"
        );
        assert!(!typing_into_text_field(&ctx), "a button is not typing");

        frame(vec![], true);
        frame(vec![], false);
        assert!(typing_into_text_field(&ctx), "the text field is");
        assert!(field.is_some());
    }

    // Regression: egui 0.37 no longer ships fonts by default (`default_fonts`
    // left its default features), so every label in the editor was drawn as
    // empty boxes.
    #[test]
    fn the_editor_context_can_draw_its_labels() {
        let ctx = themed_context();
        let mut readable = false;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            readable = ui.fonts_mut(|fonts| {
                fonts.has_glyphs(&egui::FontId::proportional(14.0), "Editor: Paint, Fill 0-9")
                    && fonts.has_glyphs(&egui::FontId::monospace(14.0), "level_01.amigo")
            });
        });
        output.textures_delta.clear();
        assert!(readable, "the editor fonts have no glyphs for plain text");
    }

    // Regression: the first editor frame uploads the font atlas, and egui
    // 0.37 asserts in debug builds that a `TexturesDelta` is empty when it is
    // dropped. `render` used to drop it as it came, so every debug build with
    // the `editor` feature panicked on its first frame.
    #[test]
    fn a_frames_texture_delta_is_emptied_before_it_is_dropped() {
        let ctx = themed_context();
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.label("font atlas");
        });
        assert!(
            !output.textures_delta.is_empty(),
            "the first frame carries the font atlas"
        );
        let mut freed = 0;
        release_textures(output.textures_delta, |_| freed += 1);
        assert_eq!(freed, 0, "nothing is released on the first frame");
    }

    #[test]
    fn a_new_context_has_the_dark_theme() {
        let ctx = themed_context();
        assert_eq!(ctx.theme(), egui::Theme::Dark);
        assert!(egui_theme::shows(&ctx, ThemeMode::Dark));
        assert!(!egui_theme::shows(
            &egui::Context::default(),
            ThemeMode::Dark
        ));
    }
}
