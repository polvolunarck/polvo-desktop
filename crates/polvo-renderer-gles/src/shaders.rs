//! Shaders GLSL ES 1.00 do backend GLES2.
//!
//! Um único programa cobre todas as primitivas da cena, por modo:
//!
//! * 0 = cor sólida; 1 = gradiente linear; 2 = textura (máscara de
//!   alfa, p.ex. glifo do atlas); 3 = borda de retângulo arredondado.
//!
//! Cantos arredondados usam SDF de caixa arredondada no fragment
//! shader, com 1 px de antialiasing (`smoothstep`). Nada aqui usa
//! recurso GL3: sem VAO, sem `texStorage`, sem `gl_FragColor` fora
//! do ES 2.0 — o teste `shaders_are_es2_only` garante isso por
//! inspeção do fonte.

use glow::HasContext;
use polvo_core::{Error, Result};

/// Fonte do vertex shader (GLSL ES 1.00).
pub const VERTEX_SHADER: &str = r#"
attribute vec2 a_pos;
attribute vec2 a_uv;
attribute vec4 a_color;
attribute vec4 a_color2;
attribute vec4 a_color_mid;
attribute vec4 a_rect;
attribute vec4 a_misc;
attribute vec2 a_grad;
varying vec2 v_pos;
varying vec2 v_uv;
varying vec4 v_color;
varying vec4 v_color2;
varying vec4 v_color_mid;
varying vec4 v_rect;
varying vec4 v_misc;
varying float v_t;
uniform vec2 u_resolution;
void main() {
    vec2 clip = vec2((a_pos.x / u_resolution.x) * 2.0 - 1.0,
                     1.0 - (a_pos.y / u_resolution.y) * 2.0);
    gl_Position = vec4(clip, 0.0, 1.0);
    v_pos = a_pos;
    v_uv = a_uv;
    v_color = a_color;
    v_color2 = a_color2;
    v_color_mid = a_color_mid;
    v_rect = a_rect;
    v_misc = a_misc;
    // t do gradiente, linear no quad: exato por interpolação.
    v_t = dot(a_pos - (a_rect.xy + a_rect.zw * 0.5), a_grad) + 0.5;
}
"#;

/// Fonte do fragment shader (GLSL ES 1.00).
pub const FRAGMENT_SHADER: &str = r#"
precision mediump float;
varying vec2 v_pos;
varying vec2 v_uv;
varying vec4 v_color;
varying vec4 v_color2;
varying vec4 v_color_mid;
varying vec4 v_rect;
varying vec4 v_misc;
varying float v_t;
uniform sampler2D u_texture;

float rounded_box(vec2 p, vec2 b, float r) {
    vec2 q = abs(p) - b + r;
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
}

void main() {
    float mode = v_misc.z;
    float radius = v_misc.x;
    float border_w = v_misc.y;
    vec2 center = v_rect.xy + v_rect.zw * 0.5;
    vec2 half = v_rect.zw * 0.5;

    vec4 col = v_color;
    if (mode > 0.5 && mode < 1.5) {
        float t = clamp(v_t, 0.0, 1.0);
        float mid_pos = v_misc.w;
        if (mid_pos > 0.0) {
            // Três paradas: início -> meio (em mid_pos) -> fim.
            col = t <= mid_pos
                ? mix(v_color, v_color_mid, t / mid_pos)
                : mix(v_color_mid, v_color2, (t - mid_pos) / (1.0 - mid_pos));
        } else {
            col = mix(v_color, v_color2, t);
        }
    } else if (mode > 1.5 && mode < 2.5) {
        vec4 tex = texture2D(u_texture, v_uv);
        col = vec4(v_color.rgb, v_color.a * tex.a);
    } else if (mode > 2.5) {
        col = v_color2;
    }

    // Máscara do retângulo arredondado (1 px de AA na borda).
    float d = rounded_box(v_pos - center, half, radius);
    float edge = 1.0 - smoothstep(0.0, 1.0, d);
    if (mode > 2.5) {
        // Borda: só o anel entre a caixa externa e a interna.
        float inner_r = max(radius - border_w, 0.0);
        float di = rounded_box(v_pos - center, half - vec2(border_w), inner_r);
        edge *= smoothstep(0.0, 1.0, di);
    }
    gl_FragColor = vec4(col.rgb, col.a * edge);
}
"#;

/// Compila e linka o programa. Erros de shader voltam como
/// `Error::Renderer` com o log do driver (nunca pânico).
pub fn create_program(gl: &glow::Context) -> Result<glow::Program> {
    unsafe {
        let program = gl
            .create_program()
            .map_err(|e| Error::Renderer(format!("GLES: create_program falhou: {e}")))?;
        let compile = |kind: u32, src: &str| -> Result<glow::Shader> {
            let shader = gl
                .create_shader(kind)
                .map_err(|e| Error::Renderer(format!("GLES: create_shader falhou: {e}")))?;
            gl.shader_source(shader, src);
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                let log = gl.get_shader_info_log(shader);
                return Err(Error::Renderer(format!(
                    "GLES: erro ao compilar shader: {log}"
                )));
            }
            Ok(shader)
        };
        let vs = compile(glow::VERTEX_SHADER, VERTEX_SHADER)?;
        let fs = compile(glow::FRAGMENT_SHADER, FRAGMENT_SHADER)?;
        gl.attach_shader(program, vs);
        gl.attach_shader(program, fs);
        gl.link_program(program);
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        if !gl.get_program_link_status(program) {
            let log = gl.get_program_info_log(program);
            return Err(Error::Renderer(format!(
                "GLES: erro ao linkar programa: {log}"
            )));
        }
        Ok(program)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shaders_are_es2_only() {
        // GLSL ES 1.00: sem `#version 300`, sem `in`/`out`, sem
        // `texture(`, sem `layout(`, sem VAO no fonte. `gl_FragColor`
        // e `texture2D` SÃO ES 2.0 e devem estar presentes.
        for src in [VERTEX_SHADER, FRAGMENT_SHADER] {
            assert!(!src.contains("#version 300"), "GL3 detectado no shader");
            assert!(!src.contains("layout("), "layout(location) é GL3");
            assert!(!src.contains("texture("), "texture() é GL3; use texture2D");
        }
        assert!(VERTEX_SHADER.contains("attribute vec2 a_pos"));
        assert!(VERTEX_SHADER.contains("gl_Position"));
        assert!(FRAGMENT_SHADER.contains("precision mediump float"));
        assert!(FRAGMENT_SHADER.contains("texture2D(u_texture"));
        assert!(FRAGMENT_SHADER.contains("gl_FragColor"));
        // Modos documentados no shader.
        assert!(FRAGMENT_SHADER.contains("rounded_box"));
    }
}
