//! Shaders WGSL e fonte bitmap 5x7 do overlay.
//!
//! Iluminação: janela suave fixa (softbox procedural) à esquerda,
//! ambiente procedural para reflexos do metal preto e do vidro. Saída
//! sempre em alfa pré-multiplicado sobre fundo transparente.

/// Uniformes compartilhados do passe 3D (layout espelhado em render.rs).
pub const SHADER_3D: &str = r#"
struct Globals {
    mvp: mat4x4<f32>,
    model: mat4x4<f32>,
    cam_pos: vec4<f32>,
    // time_s, flowing (0/1), lift, codificar sRGB manualmente (0/1)
    params: vec4<f32>,
    // aspecto, largura px, altura px, livre
    viewport: vec4<f32>,
};
@group(0) @binding(0) var<uniform> g: Globals;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) aux: vec4<f32>,
};
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) obj_pos: vec3<f32>,
    @location(3) aux: vec4<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    let world = g.model * vec4<f32>(in.pos, 1.0);
    out.clip = g.mvp * vec4<f32>(in.pos, 1.0);
    out.world_pos = world.xyz;
    out.world_normal = normalize((g.model * vec4<f32>(in.normal, 0.0)).xyz);
    out.obj_pos = in.pos;
    out.aux = in.aux;
    return out;
}

// ---------- ruído procedural ----------
fn hash13(p: vec3<f32>) -> f32 {
    var q = fract(p * 0.3183099 + vec3<f32>(0.1, 0.17, 0.13));
    q = q * 17.0;
    return fract(q.x * q.y * q.z * (q.x + q.y + q.z));
}
fn noise3(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(mix(hash13(i), hash13(i + vec3<f32>(1.0, 0.0, 0.0)), u.x),
            mix(hash13(i + vec3<f32>(0.0, 1.0, 0.0)), hash13(i + vec3<f32>(1.0, 1.0, 0.0)), u.x), u.y),
        mix(mix(hash13(i + vec3<f32>(0.0, 0.0, 1.0)), hash13(i + vec3<f32>(1.0, 0.0, 1.0)), u.x),
            mix(hash13(i + vec3<f32>(0.0, 1.0, 1.0)), hash13(i + vec3<f32>(1.0, 1.0, 1.0)), u.x), u.y),
        u.z);
}
fn fbm(p: vec3<f32>) -> f32 {
    var v = 0.0;
    var a = 0.5;
    var q = p;
    for (var i = 0; i < 4; i++) {
        v += a * noise3(q);
        q = q * 2.13 + vec3<f32>(11.3, 7.1, 5.7);
        a *= 0.5;
    }
    return v;
}

// ---------- ambiente / janela ----------
// `softbox_scale` amortece só a janela refletida: o vidro usa uma
// fração dela (senão o reflexo estoura e vira véu leitoso), enquanto
// latão e madeira mantêm a janela cheia.
fn env_color_scaled(dir: vec3<f32>, softbox_scale: f32) -> vec3<f32> {
    // Gradiente de sala: teto claro, chão quente escuro.
    let t = clamp(dir.y * 0.5 + 0.5, 0.0, 1.0);
    var col = mix(vec3<f32>(0.10, 0.075, 0.055), vec3<f32>(0.55, 0.58, 0.62), pow(t, 1.4));
    // Softbox (janela) à esquerda-alta.
    let win = normalize(vec3<f32>(-0.62, 0.58, 0.52));
    let d = dot(dir, win);
    col += vec3<f32>(1.25, 1.18, 1.05) * smoothstep(0.62, 0.96, d) * softbox_scale;
    col += vec3<f32>(0.35, 0.33, 0.30) * smoothstep(0.25, 0.85, d) * softbox_scale;
    // Preenchimento fraco e quente à direita.
    let fill = normalize(vec3<f32>(0.75, 0.05, 0.45));
    col += vec3<f32>(0.16, 0.11, 0.07) * smoothstep(0.35, 0.95, dot(dir, fill));
    return col;
}
fn env_color(dir: vec3<f32>) -> vec3<f32> {
    return env_color_scaled(dir, 1.0);
}

fn fresnel_schlick(cos_t: f32, f0: vec3<f32>) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(clamp(1.0 - cos_t, 0.0, 1.0), 5.0);
}

struct Material {
    albedo: vec3<f32>,
    roughness: f32,
    metallic: f32,
    alpha: f32,
};

fn shade(in: VsOut) -> vec4<f32> {
    let mat = in.aux.x;
    let obj = in.obj_pos;
    var n = normalize(in.world_normal);
    let v = normalize(g.cam_pos.xyz - in.world_pos);
    let l = normalize(vec3<f32>(-0.52, 0.78, 0.58));
    let time = g.params.x;

    // Funil da superfície livre do bulbo superior (areia escoando):
    // aux.z é rho (0 centro, 1 borda) na superfície, a normal dela
    // aponta para cima na tela e ela fica acima do gargalo. A malha
    // já tem a depressão, mas com normal quase plana ela lê como
    // tampa; inclinamos a normal para o eixo conforme a inclinação
    // do funil (exagerada) para a luz desenhar a tigela.
    var funnel_mask = 0.0;
    if (mat > 2.5 && mat < 3.5 && in.aux.w < 0.5) {
        funnel_mask = clamp(g.params.y, 0.0, 1.0)
            * smoothstep(0.72, 0.92, n.y)
            * smoothstep(0.02, 0.16, in.world_pos.y);
        if (funnel_mask > 0.001) {
            let rho = clamp(in.aux.z, 0.0, 1.0);
            let radial_len = max(length(in.world_pos.xz), 0.0001);
            let radial = vec3<f32>(in.world_pos.x, 0.0, in.world_pos.z) / radial_len;
            // Inclinação do funil: zero no centro e na borda, máxima
            // a meio caminho (derivada de -(1-rho^2)^2 normalizada).
            let bowl = 2.6 * rho * (1.0 - rho * rho);
            let tilt = 0.75 * bowl * funnel_mask;
            let funnel_n = normalize(vec3<f32>(-radial.x * tilt, 1.0, -radial.z * tilt));
            n = normalize(mix(n, funnel_n, funnel_mask));
        }
    }

    let h = normalize(l + v);
    let ndv = clamp(dot(n, v), 0.0, 1.0);
    let ndl = dot(n, l);

    var m: Material;
    m.alpha = 1.0;
    // Escalas de especular/reflexo por material (areia e filete são
    // foscos: sem o reflexo de borda que os fazia parecer metal).
    var spec_scale = 1.0;
    var refl_scale = -1.0; // <0: padrão conforme metallic

    if (mat < 0.5) {
        // ---- madeira média/escura das placas, veio ao longo de X ----
        // Faces laterais: faixas horizontais variando com Y; tampas:
        // faixas variando com Z. Ruído deforma as faixas (veio real).
        let warp = fbm(obj * vec3<f32>(2.2, 0.8, 2.2)) * 1.6;
        let side_bands = 0.5 + 0.5 * sin(obj.y * 64.0 + warp * 7.0
                         + fbm(vec3<f32>(obj.x * 3.0, 0.0, obj.z * 3.0)) * 5.0);
        let top_bands = 0.5 + 0.5 * sin(obj.z * 52.0 + warp * 6.0
                        + fbm(vec3<f32>(obj.x * 2.5, 4.0, 0.0)) * 4.0);
        let end_grain = smoothstep(0.55, 0.9, abs(n.y));
        let bands = mix(side_bands, top_bands, end_grain);
        let streak = fbm(vec3<f32>(obj.x * 1.6, obj.y * 26.0, obj.z * 26.0));
        let dark = vec3<f32>(0.085, 0.042, 0.018);
        let mid = vec3<f32>(0.185, 0.095, 0.042);
        let light = vec3<f32>(0.340, 0.200, 0.100);
        m.albedo = mix(dark, mid, 0.25 + 0.55 * smoothstep(0.15, 0.85, bands));
        m.albedo = mix(m.albedo, light, smoothstep(0.55, 0.95, streak) * 0.35);
        // Poros finos do veio.
        m.albedo *= 0.92 + 0.16 * noise3(obj * vec3<f32>(8.0, 90.0, 90.0));
        m.roughness = 0.42 + 0.20 * bands;
        m.metallic = 0.0;
    } else if (mat < 1.5) {
        // ---- metal preto fosco das hastes, porcas e pés ----
        let wear = fbm(obj * 14.0);
        m.albedo = mix(vec3<f32>(0.010, 0.010, 0.011),
                       vec3<f32>(0.035, 0.035, 0.038),
                       smoothstep(0.3, 0.85, wear));
        m.roughness = 0.42 + 0.20 * wear;
        m.metallic = 0.65;
    } else if (mat < 2.5) {
        // ---- vidro claro: fresnel + especular + refração fake ----
        let wobble = vec3<f32>(
            noise3(obj * 14.0 + vec3<f32>(0.0, time * 0.05, 0.0)) - 0.5,
            noise3(obj * 14.0 + vec3<f32>(7.0, 0.0, 0.0)) - 0.5,
            noise3(obj * 14.0 + vec3<f32>(0.0, 0.0, 9.0)) - 0.5);
        var ng = normalize(n + wobble * 0.02);
        // Sem cull vemos também a parede de trás, cuja normal aponta
        // para longe da câmera: sem virá-la, o fresnel dela satura em
        // 1 e o bulbo inteiro ganha um véu branco. Virada, ela se
        // comporta como a da frente (clara no centro, brilho na borda).
        if (dot(ng, v) < 0.0) {
            ng = -ng;
        }
        let ndvg = clamp(dot(ng, v), 0.0, 1.0);
        let fres = pow(1.0 - ndvg, 5.0);
        // Borda mais larga e suave que o fresnel físico, só para a
        // silhueta continuar legível sobre fundo transparente.
        let rim = pow(1.0 - ndvg, 3.0);
        // Janela refletida amortecida: reflexo de vidro, não espelho.
        let refl = env_color_scaled(reflect(-v, ng), 0.20);
        let spec = pow(clamp(dot(ng, h), 0.0, 1.0), 340.0) * 1.05
                 + pow(clamp(dot(ng, h), 0.0, 1.0), 60.0) * 0.06;
        // Faixa vertical de destaque típica de vidro soprado.
        let streak = smoothstep(0.90, 0.995, dot(reflect(-v, ng),
                         normalize(vec3<f32>(-0.62, 0.25, 0.74)))) * 0.20;
        let tint = vec3<f32>(0.94, 0.99, 0.97);
        let col = (refl * (0.006 + 0.34 * fres + 0.10 * rim)
                 + vec3<f32>(spec) + vec3<f32>(streak)) * tint;
        let alpha = clamp(0.004 + 0.30 * fres + 0.13 * rim
                        + spec * 0.35 + streak * 0.18, 0.0, 0.72);
        return finish(col, alpha);
    } else if (mat < 3.5) {
        // ---- areia preta fina ----
        // Quase preta, com variação de grão e brilhos pontuais
        // cinzentos para a superfície não virar mancha chapada.
        let grain = fbm(obj * 26.0);
        let fine = noise3(obj * 170.0);
        let dark = vec3<f32>(0.006, 0.006, 0.007);
        let mid = vec3<f32>(0.020, 0.020, 0.022);
        let light = vec3<f32>(0.055, 0.055, 0.060);
        m.albedo = mix(dark, mid, smoothstep(0.15, 0.75, grain));
        m.albedo = mix(m.albedo, light, smoothstep(0.45, 0.95, fine) * 0.7);
        m.albedo *= 0.85 + 0.30 * noise3(obj * 110.0);
        let cell = hash13(floor(obj * 300.0));
        let glint = step(0.962, cell) * pow(ndv, 2.0);
        m.albedo += vec3<f32>(0.07, 0.07, 0.075) * glint;
        m.roughness = 0.92;
        m.metallic = 0.0;
        refl_scale = 0.10;
        spec_scale = 0.30;
        if (funnel_mask > 0.001) {
            // Sombra de contato no fundo da depressão + anéis sutis
            // de escoamento andando para o centro.
            let rho = clamp(in.aux.z, 0.0, 1.0);
            let pit = exp(-pow(rho / 0.38, 2.0));
            let rings = 1.0 + 0.05 * sin(rho * 46.0 + time * 7.0) * (1.0 - rho);
            m.albedo *= (1.0 - funnel_mask * (0.30 * pit + 0.30 * pow(1.0 - rho, 1.5)))
                        * mix(1.0, rings, funnel_mask);
        }
        if (in.aux.w > 0.5) {
            // Filete: fio fino de areia preta caindo, fosco.
            let streak = 0.90 + 0.16 * sin(in.aux.z * 46.0 - time * 26.0
                         + noise3(obj * 60.0) * 6.0);
            m.albedo = vec3<f32>(0.030, 0.030, 0.033)
                     * (0.85 + 0.35 * fine) * streak
                     * mix(1.10, 0.92, clamp(in.aux.z, 0.0, 1.0));
            m.roughness = 1.0;
            spec_scale = 0.0;
            refl_scale = 0.0;
            // Afina o fio no shader: alfa cheio só no miolo do
            // cilindro, desvanecendo nas bordas da silhueta.
            m.alpha = 0.98 * smoothstep(0.45, 0.92, ndv);
        }
    } else {
        // ---- interior escuro do reservatório ----
        m.albedo = vec3<f32>(0.016, 0.014, 0.013) * (0.7 + 0.6 * fbm(obj * 8.0));
        m.roughness = 0.9;
        m.metallic = 0.0;
    }

    // Iluminação PBR simplificada.
    let f0 = mix(vec3<f32>(0.04), m.albedo, m.metallic);
    let fres = fresnel_schlick(clamp(dot(h, v), 0.0, 1.0), f0);
    let shininess = mix(420.0, 6.0, m.roughness * m.roughness);
    let spec = fres * pow(clamp(dot(n, h), 0.0, 1.0), shininess)
             * (0.35 + 2.6 * (1.0 - m.roughness)) * spec_scale;
    // Difusa com wrap suave (luz de janela difusa).
    let wrap = clamp((ndl + 0.45) / 1.45, 0.0, 1.0);
    let diffuse = m.albedo * (1.0 - m.metallic) * wrap * vec3<f32>(1.18, 1.10, 0.98);
    // Ambiente / reflexo do entorno.
    let refl_dir = reflect(-v, n);
    let env = env_color(refl_dir);
    let env_blur = env_color(normalize(mix(refl_dir, n, m.roughness * 0.75)));
    let ambient = m.albedo * (1.0 - m.metallic) * vec3<f32>(0.30, 0.29, 0.30)
                * (0.55 + 0.45 * n.y);
    var refl_k = mix(0.55, 1.15, m.metallic);
    if (refl_scale >= 0.0) {
        refl_k = refl_scale;
    }
    let reflection = mix(env, env_blur, m.roughness)
                   * fresnel_schlick(ndv, f0)
                   * refl_k;
    // Verniz sutil na madeira.
    var clearcoat = vec3<f32>(0.0);
    if (mat < 0.5) {
        clearcoat = vec3<f32>(pow(clamp(dot(n, h), 0.0, 1.0), 90.0) * 0.16
                    + pow(1.0 - ndv, 5.0) * 0.10);
    }
    let col = diffuse + ambient + spec + reflection + clearcoat;
    return finish(col, m.alpha);
}

fn finish(col: vec3<f32>, alpha: f32) -> vec4<f32> {
    // Exposição + compressão suave de altas luzes.
    let exposed = vec3<f32>(1.0) - exp(-col * 1.35);
    var premul = exposed * alpha;
    if (g.params.w > 0.5) {
        premul = pow(max(premul, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
    }
    return vec4<f32>(premul, alpha);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return shade(in);
}
"#;

/// Simulação das partículas de areia em compute shader.
/// Estado por partícula: posição no espaço do objeto + semente.
pub const SHADER_PARTICLE_COMPUTE: &str = r#"
struct SimParams {
    // direção da gravidade (xyz) e distância até o monte (w)
    down: vec4<f32>,
    // dt, tempo, flowing (0/1), reset (0/1)
    params: vec4<f32>,
};
@group(0) @binding(0) var<uniform> sim: SimParams;
@group(0) @binding(1) var<storage, read_write> particles: array<vec4<f32>>;

fn hash1(n: f32) -> f32 {
    return fract(sin(n * 127.1) * 43758.5453);
}

@compute @workgroup_size(256)
fn cs_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= arrayLength(&particles)) { return; }
    var p = particles[i];
    let seed = p.w;
    let dt = sim.params.x;
    let time = sim.params.y;
    let down = sim.down.xyz;
    let end_t = max(sim.down.w, 0.05);

    var t = dot(p.xyz, down);
    if (sim.params.w > 0.5 || t > end_t || t < -0.05) {
        let r1 = hash1(seed * 91.7 + floor(time * 7.0) + f32(i) * 0.013);
        let r2 = hash1(seed * 47.3 + f32(i) * 0.029);
        let ang = r1 * 6.2831853;
        let rad = 0.0100 * sqrt(r2);
        let side = normalize(cross(down, vec3<f32>(0.0, 0.0, 1.0)));
        let side2 = cross(down, side);
        // Reset: distribui ao longo de todo o filete. Renascer
        // normal: volta ao gargalo com pequeno atraso.
        var start_t = -0.03 * r2;
        if (sim.params.w > 0.5) {
            start_t = r2 * end_t;
        }
        let pos = side * (cos(ang) * rad) + side2 * (sin(ang) * rad)
              + down * start_t;
        p = vec4<f32>(pos, seed);
        t = dot(p.xyz, down);
    }
    // Aceleração ao longo da queda.
    let speed = 0.55 + 2.6 * sqrt(max(t, 0.0));
    let side = normalize(cross(down, vec3<f32>(0.0, 0.0, 1.0)));
    // Tremulação lateral mínima.
    let pos = p.xyz + down * (speed * dt)
            + side * (sin(time * 31.0 + seed * 80.0) * 0.00035);
    p = vec4<f32>(pos, seed);
    particles[i] = p;
}
"#;

/// Billboards instanciados das partículas.
pub const SHADER_PARTICLE_RENDER: &str = r#"
struct Globals {
    mvp: mat4x4<f32>,
    model: mat4x4<f32>,
    cam_pos: vec4<f32>,
    params: vec4<f32>,
    viewport: vec4<f32>,
};
@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> particles: array<vec4<f32>>;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) shade: f32,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32,
           @builtin(instance_index) ii: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0));
    let corner = corners[vi % 6u];
    let p = particles[ii];
    var out: VsOut;
    var clip = g.mvp * vec4<f32>(p.xyz, 1.0);
    // Tamanho em pixels, independente da distância. Só uma fração
    // dos grãos é desenhada: os 8192 juntos formariam uma bainha
    // sólida em volta do filete em vez de grãos soltos caindo.
    let keep = step(fract(p.w * 9.17 + 0.31), 0.035);
    let size_px = (1.25 + fract(p.w * 7.31) * 1.0) * keep;
    let flowing = g.params.y;
    clip.x += corner.x * (size_px * 2.0 / g.viewport.y) * clip.w * flowing;
    clip.y += corner.y * (size_px * 2.0 / g.viewport.z) * clip.w * flowing;
    out.clip = clip;
    out.local = corner;
    out.shade = 0.50 + fract(p.w * 13.7) * 0.65;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let d = length(in.local);
    let alpha = smoothstep(1.0, 0.35, d) * 0.95 * g.params.y;
    let col = vec3<f32>(0.045, 0.045, 0.050) * in.shade;
    let exposed = vec3<f32>(1.0) - exp(-col * 1.35);
    var premul = exposed * alpha;
    if (g.params.w > 0.5) {
        premul = pow(max(premul, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
    }
    return vec4<f32>(premul, alpha);
}
"#;

/// Fallback das partículas sem storage buffer no vertex shader:
/// posição derivada de hash(instância) + tempo (uniformes).
pub const SHADER_PARTICLE_FALLBACK: &str = r#"
struct Globals {
    mvp: mat4x4<f32>,
    model: mat4x4<f32>,
    cam_pos: vec4<f32>,
    params: vec4<f32>,
    viewport: vec4<f32>,
};
struct SimParams {
    down: vec4<f32>,
    params: vec4<f32>,
};
@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<uniform> sim: SimParams;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) shade: f32,
};

fn hash1(n: f32) -> f32 {
    return fract(sin(n * 127.1) * 43758.5453);
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32,
           @builtin(instance_index) ii: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0));
    let corner = corners[vi % 6u];
    let seed = hash1(f32(ii) * 0.6180339);
    let phase = fract(seed + g.params.x * 2.4);
    let down = sim.down.xyz;
    let end_t = max(sim.down.w, 0.05);
    let ang = hash1(seed * 91.7) * 6.2831853;
    let rad = 0.0100 * sqrt(hash1(seed * 47.3));
    let side = normalize(cross(down, vec3<f32>(0.0, 0.0, 1.0)));
    let side2 = cross(down, side);
    let pos = down * (phase * phase * end_t)
            + side * (cos(ang) * rad) + side2 * (sin(ang) * rad);
    var out: VsOut;
    var clip = g.mvp * vec4<f32>(pos, 1.0);
    let keep = step(fract(seed * 9.17 + 0.31), 0.035);
    let size_px = (1.25 + fract(seed * 7.31) * 1.0) * keep;
    let flowing = g.params.y;
    clip.x += corner.x * (size_px * 2.0 / g.viewport.y) * clip.w * flowing;
    clip.y += corner.y * (size_px * 2.0 / g.viewport.z) * clip.w * flowing;
    out.clip = clip;
    out.local = corner;
    out.shade = 0.50 + fract(seed * 13.7) * 0.65;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let d = length(in.local);
    let alpha = smoothstep(1.0, 0.35, d) * 0.95 * g.params.y;
    let col = vec3<f32>(0.045, 0.045, 0.050) * in.shade;
    let exposed = vec3<f32>(1.0) - exp(-col * 1.35);
    var premul = exposed * alpha;
    if (g.params.w > 0.5) {
        premul = pow(max(premul, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
    }
    return vec4<f32>(premul, alpha);
}
"#;

/// Overlay 2D: painéis SDF arredondados, sombra elíptica e texto.
pub const SHADER_OVERLAY: &str = r#"
struct OverlayGlobals {
    // largura px, altura px, codificar sRGB (0/1), livre
    viewport: vec4<f32>,
};
@group(0) @binding(0) var<uniform> og: OverlayGlobals;

struct VsIn {
    @location(0) pos: vec2<f32>,      // normalizado 0..1, origem superior esquerda
    @location(1) local: vec2<f32>,    // px em relação ao centro do quad
    @location(2) color: vec4<f32>,    // RGB linear + alfa
    @location(3) params: vec4<f32>,   // tipo, meia-largura px, meia-altura px, raio px
    @location(4) params2: vec4<f32>,  // largura da borda px, borda RGB
};
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) params: vec4<f32>,
    @location(3) params2: vec4<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    out.clip = vec4<f32>(in.pos.x * 2.0 - 1.0, 1.0 - in.pos.y * 2.0, 0.0, 1.0);
    out.local = in.local;
    out.color = in.color;
    out.params = in.params;
    out.params2 = in.params2;
    return out;
}

fn sd_round_box(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - half + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let kind = in.params.x;
    var col = in.color.rgb;
    var alpha = in.color.a;
    if (kind < 0.5) {
        // Retângulo arredondado com borda sutil.
        let d = sd_round_box(in.local, in.params.yz, in.params.w);
        let fill_a = smoothstep(0.8, -0.8, d);
        let border_w = in.params2.x;
        if (border_w > 0.01) {
            let inner = smoothstep(0.8, -0.8, d + border_w);
            col = mix(in.params2.yzw, col, inner);
        }
        alpha *= fill_a;
    } else if (kind < 1.5) {
        // Sombra de contato elíptica suave.
        let q = in.local / max(in.params.yz, vec2<f32>(1.0));
        let r2 = dot(q, q);
        alpha *= pow(clamp(1.0 - r2, 0.0, 1.0), 1.8);
    } else {
        // Pixel de texto / botão circular: disco suave.
        let d = sd_round_box(in.local, in.params.yz, in.params.w);
        alpha *= smoothstep(0.8, -0.8, d);
    }
    var premul = col * alpha;
    if (og.viewport.z > 0.5) {
        premul = pow(max(premul, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
    }
    return vec4<f32>(premul, alpha);
}
"#;

// ---------------------------------------------------------------------
// Fonte bitmap 5x7. Cada glifo: 7 linhas de 5 caracteres ('#' = aceso).
// ---------------------------------------------------------------------

/// Normaliza um caractere para o glifo disponível (acentos -> base).
pub fn normalize_char(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => {
            if c.is_uppercase() {
                'A'
            } else {
                'a'
            }
        }
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => {
            if c.is_uppercase() {
                'E'
            } else {
                'e'
            }
        }
        'í' | 'ì' | 'î' | 'Í' | 'Ì' | 'Î' => {
            if c.is_uppercase() {
                'I'
            } else {
                'i'
            }
        }
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => {
            if c.is_uppercase() {
                'O'
            } else {
                'o'
            }
        }
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => {
            if c.is_uppercase() {
                'U'
            } else {
                'u'
            }
        }
        'ç' => 'c',
        'Ç' => 'C',
        'ñ' => 'n',
        'Ñ' => 'N',
        'º' | '°' => 'o',
        'ª' => 'a',
        '–' | '—' => '-',
        '×' => 'x',
        other => other,
    }
}

/// Linhas do glifo 5x7, ou `None` para espaço/desconhecido.
pub fn glyph(c: char) -> Option<[&'static str; 7]> {
    let rows = match normalize_char(c) {
        'A' => [
            ".###.", "#...#", "#...#", "#####", "#...#", "#...#", "#...#",
        ],
        'B' => [
            "####.", "#...#", "#...#", "####.", "#...#", "#...#", "####.",
        ],
        'C' => [
            ".####", "#....", "#....", "#....", "#....", "#....", ".####",
        ],
        'D' => [
            "###..", "#..#.", "#...#", "#...#", "#...#", "#..#.", "###..",
        ],
        'E' => [
            "#####", "#....", "#....", "####.", "#....", "#....", "#####",
        ],
        'F' => [
            "#####", "#....", "#....", "####.", "#....", "#....", "#....",
        ],
        'G' => [
            ".####", "#....", "#....", "#.###", "#...#", "#...#", ".###.",
        ],
        'H' => [
            "#...#", "#...#", "#...#", "#####", "#...#", "#...#", "#...#",
        ],
        'I' => [
            ".###.", "..#..", "..#..", "..#..", "..#..", "..#..", ".###.",
        ],
        'J' => [
            "..###", "...#.", "...#.", "...#.", "...#.", "#..#.", ".##..",
        ],
        'K' => [
            "#...#", "#..#.", "#.#..", "##...", "#.#..", "#..#.", "#...#",
        ],
        'L' => [
            "#....", "#....", "#....", "#....", "#....", "#....", "#####",
        ],
        'M' => [
            "#...#", "##.##", "#.#.#", "#.#.#", "#...#", "#...#", "#...#",
        ],
        'N' => [
            "#...#", "##..#", "#.#.#", "#..##", "#...#", "#...#", "#...#",
        ],
        'O' => [
            ".###.", "#...#", "#...#", "#...#", "#...#", "#...#", ".###.",
        ],
        'P' => [
            "####.", "#...#", "#...#", "####.", "#....", "#....", "#....",
        ],
        'Q' => [
            ".###.", "#...#", "#...#", "#...#", "#.#.#", "#..#.", ".##.#",
        ],
        'R' => [
            "####.", "#...#", "#...#", "####.", "#.#..", "#..#.", "#...#",
        ],
        'S' => [
            ".####", "#....", "#....", ".###.", "....#", "....#", "####.",
        ],
        'T' => [
            "#####", "..#..", "..#..", "..#..", "..#..", "..#..", "..#..",
        ],
        'U' => [
            "#...#", "#...#", "#...#", "#...#", "#...#", "#...#", ".###.",
        ],
        'V' => [
            "#...#", "#...#", "#...#", "#...#", "#...#", ".#.#.", "..#..",
        ],
        'W' => [
            "#...#", "#...#", "#...#", "#.#.#", "#.#.#", "##.##", "#...#",
        ],
        'X' => [
            "#...#", ".#.#.", "..#..", "..#..", "..#..", ".#.#.", "#...#",
        ],
        'Y' => [
            "#...#", "#...#", ".#.#.", "..#..", "..#..", "..#..", "..#..",
        ],
        'Z' => [
            "#####", "....#", "...#.", "..#..", ".#...", "#....", "#####",
        ],
        'a' => [
            ".....", ".....", ".####", "....#", ".####", "#...#", ".####",
        ],
        'b' => [
            "#....", "#....", "####.", "#...#", "#...#", "#...#", "####.",
        ],
        'c' => [
            ".....", ".....", ".####", "#....", "#....", "#....", ".####",
        ],
        'd' => [
            "....#", "....#", ".####", "#...#", "#...#", "#...#", ".####",
        ],
        'e' => [
            ".....", ".....", ".###.", "#...#", "#####", "#....", ".###.",
        ],
        'f' => [
            "..##.", ".#...", ".#...", "####.", ".#...", ".#...", ".#...",
        ],
        'g' => [
            ".....", ".####", "#...#", "#...#", ".####", "....#", ".###.",
        ],
        'h' => [
            "#....", "#....", "####.", "#...#", "#...#", "#...#", "#...#",
        ],
        'i' => [
            "..#..", ".....", ".##..", "..#..", "..#..", "..#..", ".###.",
        ],
        'j' => [
            "...#.", ".....", "..##.", "...#.", "...#.", "...#.", ".##..",
        ],
        'k' => [
            "#....", "#....", "#..#.", "#.#..", "##...", "#.#..", "#..#.",
        ],
        'l' => [
            ".##..", "..#..", "..#..", "..#..", "..#..", "..#..", ".###.",
        ],
        'm' => [
            ".....", ".....", "##.#.", "#.#.#", "#.#.#", "#.#.#", "#.#.#",
        ],
        'n' => [
            ".....", ".....", "####.", "#...#", "#...#", "#...#", "#...#",
        ],
        'o' => [
            ".....", ".....", ".###.", "#...#", "#...#", "#...#", ".###.",
        ],
        'p' => [
            ".....", ".....", "####.", "#...#", "####.", "#....", "#....",
        ],
        'q' => [
            ".....", ".....", ".####", "#...#", ".####", "....#", "....#",
        ],
        'r' => [
            ".....", ".....", "#.##.", "##..#", "#....", "#....", "#....",
        ],
        's' => [
            ".....", ".....", ".####", "#....", ".###.", "....#", "####.",
        ],
        't' => [
            ".#...", ".#...", "####.", ".#...", ".#...", ".#..#", "..##.",
        ],
        'u' => [
            ".....", ".....", "#...#", "#...#", "#...#", "#..##", ".##.#",
        ],
        'v' => [
            ".....", ".....", "#...#", "#...#", "#...#", ".#.#.", "..#..",
        ],
        'w' => [
            ".....", ".....", "#...#", "#.#.#", "#.#.#", "#.#.#", ".#.#.",
        ],
        'x' => [
            ".....", ".....", "#...#", ".#.#.", "..#..", ".#.#.", "#...#",
        ],
        'y' => [
            ".....", ".....", "#...#", "#...#", ".####", "....#", ".###.",
        ],
        'z' => [
            ".....", ".....", "#####", "...#.", "..#..", ".#...", "#####",
        ],
        '0' => [
            ".###.", "#..##", "#.#.#", "##..#", "#...#", "#...#", ".###.",
        ],
        '1' => [
            "..#..", ".##..", "..#..", "..#..", "..#..", "..#..", ".###.",
        ],
        '2' => [
            ".###.", "#...#", "....#", "...#.", "..#..", ".#...", "#####",
        ],
        '3' => [
            "#####", "...#.", "..#..", "...#.", "....#", "#...#", ".###.",
        ],
        '4' => [
            "...#.", "..##.", ".#.#.", "#..#.", "#####", "...#.", "...#.",
        ],
        '5' => [
            "#####", "#....", "####.", "....#", "....#", "#...#", ".###.",
        ],
        '6' => [
            ".###.", "#....", "#....", "####.", "#...#", "#...#", ".###.",
        ],
        '7' => [
            "#####", "....#", "...#.", "..#..", "..#..", "..#..", "..#..",
        ],
        '8' => [
            ".###.", "#...#", "#...#", ".###.", "#...#", "#...#", ".###.",
        ],
        '9' => [
            ".###.", "#...#", "#...#", ".####", "....#", "....#", ".###.",
        ],
        ':' => [
            ".....", "..#..", "..#..", ".....", "..#..", "..#..", ".....",
        ],
        '/' => [
            "....#", "....#", "...#.", "..#..", ".#...", "#....", "#....",
        ],
        '.' => [
            ".....", ".....", ".....", ".....", ".....", ".##..", ".##..",
        ],
        ',' => [
            ".....", ".....", ".....", ".....", ".##..", ".##..", ".#...",
        ],
        '-' => [
            ".....", ".....", ".....", "#####", ".....", ".....", ".....",
        ],
        '+' => [
            ".....", "..#..", "..#..", "#####", "..#..", "..#..", ".....",
        ],
        '%' => [
            "##..#", "##.#.", "....#", "...#.", "..#..", ".#...", "#..##",
        ],
        '(' => [
            "...##", "..#..", ".#...", ".#...", ".#...", "..#..", "...##",
        ],
        ')' => [
            "##...", "..#..", "...#.", "...#.", "...#.", "..#..", "##...",
        ],
        '!' => [
            "..#..", "..#..", "..#..", "..#..", "..#..", ".....", "..#..",
        ],
        '?' => [
            ".###.", "#...#", "....#", "..##.", "..#..", ".....", "..#..",
        ],
        _ => return None,
    };
    Some(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_cover_required_charset() {
        for c in "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789:/.-+%()!?,".chars()
        {
            let g = glyph(c).unwrap_or_else(|| panic!("sem glifo para {c}"));
            assert!(g.iter().all(|row| row.len() == 5));
        }
        assert_eq!(normalize_char('ç'), 'c');
        assert_eq!(normalize_char('Ã'), 'A');
        assert!(glyph(' ').is_none());
    }
}
