use glow::HasContext;
use std::sync::{Arc, Mutex};

const BLUR_W: i32 = 320;
const BLUR_H: i32 = 180;

const VERT_SRC: &str = r#"#version 140
out vec2 v_uv;
void main() {
    vec2 pos = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
    v_uv = pos;
    gl_Position = vec4(pos * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const FRAG_SRC: &str = r#"#version 140
in vec2 v_uv;
out vec4 frag_color;
uniform sampler2D u_tex;
uniform vec2 u_texel_offset;
void main() {
    vec4 acc = texture(u_tex, v_uv + vec2(-u_texel_offset.x, -u_texel_offset.y));
    acc += texture(u_tex, v_uv + vec2( u_texel_offset.x, -u_texel_offset.y));
    acc += texture(u_tex, v_uv + vec2(-u_texel_offset.x,  u_texel_offset.y));
    acc += texture(u_tex, v_uv + vec2( u_texel_offset.x,  u_texel_offset.y));
    frag_color = vec4(acc.rgb * 0.25, 1.0);
}
"#;

struct KawaseGlInner {
    initialized: bool,
    failed: bool,
    program: Option<glow::Program>,
    vao: Option<glow::VertexArray>,
    fbo: Option<glow::Framebuffer>,
    mid_tex: Option<glow::Texture>,
    u_tex: Option<glow::UniformLocation>,
    u_offset: Option<glow::UniformLocation>,
    last_version: u64,
    last_sigma_x10: i32,
}

impl Default for KawaseGlInner {
    fn default() -> Self {
        Self {
            initialized: false,
            failed: false,
            program: None,
            vao: None,
            fbo: None,
            mid_tex: None,
            u_tex: None,
            u_offset: None,
            last_version: u64::MAX,
            last_sigma_x10: -1,
        }
    }
}

/// Real-time 2-pass GPU Kawase Blur executed inside `egui_glow::CallbackFn`.
/// Updates `dst_tex_id` (`app_wallpaper_blur`) in-place so all frosted panels sample
/// the freshly blurred wallpaper via ordinary `egui::Mesh` UV mapping with zero GL leaks.
#[derive(Clone, Default)]
pub struct KawaseBlur {
    inner: Arc<Mutex<KawaseGlInner>>,
}

impl KawaseBlur {
    pub fn is_failed(&self) -> bool {
        self.inner.lock().map(|g| g.failed).unwrap_or(true)
    }

    pub fn make_paint_callback(
        &self,
        rect: egui::Rect,
        src_tex_id: egui::TextureId,
        dst_tex_id: egui::TextureId,
        sigma: f32,
        version: u64,
    ) -> egui::PaintCallback {
        let inner = self.inner.clone();
        let cb = eframe::egui_glow::CallbackFn::new(move |_info, painter| {
            let gl = painter.gl();
            let Some(src_gl) = painter.texture(src_tex_id) else {
                return;
            };
            let Some(dst_gl) = painter.texture(dst_tex_id) else {
                return;
            };
            let mut st = match inner.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            if st.failed {
                return;
            }
            let sigma_x10 = (sigma * 10.0).round() as i32;
            if st.initialized && st.last_version == version && st.last_sigma_x10 == sigma_x10 {
                return;
            }
            unsafe {
                if !st.initialized {
                    if let Err(_err) = init_gl(gl, &mut st) {
                        st.failed = true;
                        return;
                    }
                    st.initialized = true;
                }
                let (Some(prog), Some(vao), Some(fbo), Some(mid_tex)) =
                    (st.program, st.vao, st.fbo, st.mid_tex)
                else {
                    st.failed = true;
                    return;
                };

                // Save existing GL state used by egui_glow
                let prev_fbo = gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING);
                let prev_prog = gl.get_parameter_program(glow::CURRENT_PROGRAM);
                let prev_vao = gl.get_parameter_vertex_array(glow::VERTEX_ARRAY_BINDING);
                let prev_active = gl.get_parameter_i32(glow::ACTIVE_TEXTURE) as u32;
                let prev_tex = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);
                let mut prev_vp = [0i32; 4];
                gl.get_parameter_i32_slice(glow::VIEWPORT, &mut prev_vp);
                let prev_scissor = gl.is_enabled(glow::SCISSOR_TEST);
                let prev_blend = gl.is_enabled(glow::BLEND);
                let prev_depth = gl.is_enabled(glow::DEPTH_TEST);
                let prev_cull = gl.is_enabled(glow::CULL_FACE);

                gl.disable(glow::SCISSOR_TEST);
                gl.disable(glow::BLEND);
                gl.disable(glow::DEPTH_TEST);
                gl.disable(glow::CULL_FACE);

                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                gl.viewport(0, 0, BLUR_W, BLUR_H);
                gl.use_program(Some(prog));
                gl.bind_vertex_array(Some(vao));
                gl.active_texture(glow::TEXTURE0);
                if let Some(loc) = &st.u_tex {
                    gl.uniform_1_i32(Some(loc), 0);
                }

                let tx = 1.0 / BLUR_W as f32;
                let ty = 1.0 / BLUR_H as f32;
                let k1 = (sigma * 0.14).clamp(0.5, 2.5);
                let k2 = (sigma * 0.28).clamp(1.0, 5.0);

                // Pass 1: src_gl -> mid_tex
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(mid_tex),
                    0,
                );
                gl.bind_texture(glow::TEXTURE_2D, Some(src_gl));
                if let Some(loc) = &st.u_offset {
                    gl.uniform_2_f32(Some(loc), tx * k1, ty * k1);
                }
                gl.draw_arrays(glow::TRIANGLES, 0, 3);

                // Pass 2: mid_tex -> dst_gl (app_wallpaper_blur)
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(dst_gl),
                    0,
                );
                gl.bind_texture(glow::TEXTURE_2D, Some(mid_tex));
                if let Some(loc) = &st.u_offset {
                    gl.uniform_2_f32(Some(loc), tx * k2, ty * k2);
                }
                gl.draw_arrays(glow::TRIANGLES, 0, 3);

                // Ensure mip/filter safety on dst_gl
                gl.bind_texture(glow::TEXTURE_2D, Some(dst_gl));
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);

                // Restore egui_glow GL state completely
                gl.bind_texture(glow::TEXTURE_2D, prev_tex);
                gl.active_texture(prev_active);
                gl.bind_vertex_array(prev_vao);
                gl.use_program(prev_prog);
                gl.bind_framebuffer(glow::FRAMEBUFFER, prev_fbo);
                gl.viewport(prev_vp[0], prev_vp[1], prev_vp[2], prev_vp[3]);
                if prev_scissor { gl.enable(glow::SCISSOR_TEST); } else { gl.disable(glow::SCISSOR_TEST); }
                if prev_blend { gl.enable(glow::BLEND); } else { gl.disable(glow::BLEND); }
                if prev_depth { gl.enable(glow::DEPTH_TEST); } else { gl.disable(glow::DEPTH_TEST); }
                if prev_cull { gl.enable(glow::CULL_FACE); } else { gl.disable(glow::CULL_FACE); }
            }
            st.last_version = version;
            st.last_sigma_x10 = sigma_x10;
        });

        egui::PaintCallback {
            rect,
            callback: Arc::new(cb),
        }
    }
}

unsafe fn init_gl(gl: &glow::Context, st: &mut KawaseGlInner) -> Result<(), String> {
    unsafe {
        let program = gl.create_program()?;
        let vs = gl.create_shader(glow::VERTEX_SHADER)?;
        gl.shader_source(vs, VERT_SRC);
        gl.compile_shader(vs);
        if !gl.get_shader_compile_status(vs) {
            let log = gl.get_shader_info_log(vs);
            gl.delete_shader(vs);
            gl.delete_program(program);
            return Err(format!("vs: {log}"));
        }
        let fs = gl.create_shader(glow::FRAGMENT_SHADER)?;
        gl.shader_source(fs, FRAG_SRC);
        gl.compile_shader(fs);
        if !gl.get_shader_compile_status(fs) {
            let log = gl.get_shader_info_log(fs);
            gl.delete_shader(vs);
            gl.delete_shader(fs);
            gl.delete_program(program);
            return Err(format!("fs: {log}"));
        }
        gl.attach_shader(program, vs);
        gl.attach_shader(program, fs);
        gl.link_program(program);
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        if !gl.get_program_link_status(program) {
            let log = gl.get_program_info_log(program);
            gl.delete_program(program);
            return Err(format!("link: {log}"));
        }

        let vao = gl.create_vertex_array()?;
        let fbo = gl.create_framebuffer()?;
        let mid_tex = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(mid_tex));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA as i32,
            BLUR_W,
            BLUR_H,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        gl.bind_texture(glow::TEXTURE_2D, None);

        st.u_tex = gl.get_uniform_location(program, "u_tex");
        st.u_offset = gl.get_uniform_location(program, "u_texel_offset");
        st.program = Some(program);
        st.vao = Some(vao);
        st.fbo = Some(fbo);
        st.mid_tex = Some(mid_tex);
        Ok(())
    }
}
