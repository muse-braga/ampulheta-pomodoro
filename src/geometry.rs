//! Geometria procedural da ampulheta.
//!
//! Espaço do objeto: eixo Y vertical (0 = em pé), altura total ~2.0
//! (y de -1.0 a 1.0), tampas de madeira com raio ~0.53, bulbos de vidro
//! com raio máximo ~0.345 e gargalo estreito no centro.
//!
//! A areia é gerada a cada quadro em relação à gravidade da tela:
//! `SceneState::sand_top` é a fração no bulbo *visualmente* superior,
//! qualquer que seja a rotação. Por isso as superfícies são construídas
//! ao longo do eixo da gravidade expresso no espaço do objeto
//! (`up = (sin θ, cos θ, 0)`), e não ao longo do eixo do objeto. Com
//! θ = PI a areia restante aparece no bulbo que era o inferior; com
//! θ = PI/2 (deitada) ela forma poças laterais niveladas. Durante a
//! virada, as quantidades dos dois bulbos são interpoladas (areia
//! tombando), sem saltos.

use crate::scene::SceneState;
use std::f32::consts::TAU;

pub const MAT_WOOD: f32 = 0.0;
pub const MAT_BRASS: f32 = 1.0;
pub const MAT_GLASS: f32 = 2.0;
pub const MAT_SAND: f32 = 3.0;
pub const MAT_INTERIOR: f32 = 4.0;

/// Vértice 3D: posição, normal e dados auxiliares
/// (material, u, v, extra). `extra` marca o filete de areia (1.0).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub aux: [f32; 4],
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl Mesh {
    pub fn new() -> Self {
        Self::default()
    }

    fn push(&mut self, v: Vertex) -> u32 {
        self.vertices.push(v);
        (self.vertices.len() - 1) as u32
    }

    fn tri(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend_from_slice(&[a, b, c]);
    }

    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.tri(a, b, c);
        self.tri(a, c, d);
    }

    pub fn append(&mut self, other: &Mesh) {
        let base = self.vertices.len() as u32;
        self.vertices.extend_from_slice(&other.vertices);
        self.indices.extend(other.indices.iter().map(|i| i + base));
    }
}

// ---------------------------------------------------------------------
// Utilidades vetoriais mínimas.
// ---------------------------------------------------------------------

pub type V3 = [f32; 3];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn scale(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn len(a: V3) -> f32 {
    dot(a, a).sqrt()
}
pub fn normalize(a: V3) -> V3 {
    let l = len(a);
    if l > 1e-9 {
        scale(a, 1.0 / l)
    } else {
        [0.0, 1.0, 0.0]
    }
}

fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}
fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = clamp01((x - a) / (b - a));
    t * t * (3.0 - 2.0 * t)
}
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

// ---------------------------------------------------------------------
// Lathe (superfície de revolução em torno do eixo Y).
// ---------------------------------------------------------------------

/// Revolve um perfil `(raio, y)` ordenado de baixo para cima, com
/// normais suaves ao longo do perfil.
pub fn lathe(profile: &[(f32, f32)], segments: usize, material: f32, u_repeat: f32) -> Mesh {
    let mut mesh = Mesh::new();
    let n = profile.len();
    if n < 2 || segments < 3 {
        return mesh;
    }
    let mut normals = vec![(0.0f32, 1.0f32); n];
    for i in 0..n {
        let mut acc = (0.0f32, 0.0f32);
        for (a, b) in [(i.wrapping_sub(1), i), (i, i + 1)] {
            if a < n && b < n {
                let dr = profile[b].0 - profile[a].0;
                let dy = profile[b].1 - profile[a].1;
                let l = (dr * dr + dy * dy).sqrt();
                if l > 1e-9 {
                    acc.0 += dy / l;
                    acc.1 += -dr / l;
                }
            }
        }
        let l = (acc.0 * acc.0 + acc.1 * acc.1).sqrt();
        if l > 1e-9 {
            normals[i] = (acc.0 / l, acc.1 / l);
        }
    }
    let mut vs = vec![0.0f32; n];
    for i in 1..n {
        let dr = profile[i].0 - profile[i - 1].0;
        let dy = profile[i].1 - profile[i - 1].1;
        vs[i] = vs[i - 1] + (dr * dr + dy * dy).sqrt();
    }

    for i in 0..n {
        let (r, y) = profile[i];
        let (nr, ny) = normals[i];
        for j in 0..=segments {
            let a = (j as f32 / segments as f32) * TAU;
            let (s, c) = a.sin_cos();
            mesh.push(Vertex {
                pos: [r * s, y, r * c],
                normal: normalize([nr * s, ny, nr * c]),
                aux: [
                    material,
                    (j as f32 / segments as f32) * u_repeat,
                    vs[i],
                    0.0,
                ],
            });
        }
    }
    let ring = (segments + 1) as u32;
    for i in 0..n - 1 {
        for j in 0..segments as u32 {
            let a = i as u32 * ring + j;
            mesh.quad(a, a + 1, a + ring + 1, a + ring);
        }
    }
    mesh
}

/// Amostra uma curva suave (Catmull-Rom) pelos pontos de controle.
fn smooth_profile(keys: &[(f32, f32)], per: usize) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    let n = keys.len();
    for i in 0..n - 1 {
        let p0 = keys[i.saturating_sub(1)];
        let p1 = keys[i];
        let p2 = keys[i + 1];
        let p3 = keys[(i + 2).min(n - 1)];
        for k in 0..per {
            let t = k as f32 / per as f32;
            let t2 = t * t;
            let t3 = t2 * t;
            let cr = |a: f32, b: f32, c: f32, d: f32| {
                0.5 * ((2.0 * b)
                    + (-a + c) * t
                    + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
                    + (-a + 3.0 * b - 3.0 * c + d) * t3)
            };
            out.push((
                cr(p0.0, p1.0, p2.0, p3.0).max(0.0),
                cr(p0.1, p1.1, p2.1, p3.1),
            ));
        }
    }
    out.push(*keys.last().unwrap());
    out
}

fn translate(mesh: &mut Mesh, offset: V3) {
    for v in &mut mesh.vertices {
        v.pos = add(v.pos, offset);
    }
}

// ---------------------------------------------------------------------
// Dimensões compartilhadas.
// ---------------------------------------------------------------------

pub const CAP_RADIUS: f32 = 0.53;
pub const HALF_HEIGHT: f32 = 1.0;
pub const BULB_CENTER_Y: f32 = 0.44;
/// Semieixos do elipsoide que aproxima o interior de cada bulbo.
const BULB_AXES: V3 = [0.322, 0.40, 0.322];

/// Raio externo do vidro em função de y (simétrico).
pub fn glass_radius(y: f32) -> f32 {
    let keys: [(f32, f32); 10] = [
        (0.0, 0.042),
        (0.055, 0.050),
        (0.13, 0.105),
        (0.23, 0.215),
        (0.33, 0.300),
        (0.44, 0.345),
        (0.56, 0.336),
        (0.68, 0.290),
        (0.78, 0.212),
        (0.845, 0.150),
    ];
    let t = y.abs();
    if t >= keys[9].0 {
        return keys[9].1;
    }
    for w in keys.windows(2) {
        if t >= w[0].0 && t <= w[1].0 {
            let f = smoothstep(w[0].0, w[1].0, t);
            return lerp(w[0].1, w[1].1, f);
        }
    }
    keys[0].1
}

// ---------------------------------------------------------------------
// Peças estáticas: tampas, colunas, bezels, vidro.
// ---------------------------------------------------------------------

/// Perfil da tampa inferior (madeira), de baixo para cima, com sulco
/// para a faixa-vidro do reservatório, chanfros e assento do bulbo.
fn cap_profile() -> Vec<(f32, f32)> {
    let keys: [(f32, f32); 22] = [
        (0.0, -1.0),
        (0.34, -1.0),
        (0.44, -0.998),
        (0.505, -0.978),
        (0.53, -0.955),
        (0.532, -0.940),
        (0.500, -0.932),
        (0.487, -0.925),
        (0.487, -0.868),
        (0.500, -0.860),
        (0.530, -0.850),
        (0.528, -0.838),
        (0.500, -0.826),
        (0.478, -0.818),
        (0.478, -0.808),
        (0.440, -0.796),
        (0.380, -0.784),
        (0.310, -0.776),
        (0.245, -0.772),
        (0.205, -0.778),
        (0.160, -0.792),
        (0.0, -0.800),
    ];
    smooth_profile(&keys, 4)
}

fn mirror_y(mesh: &Mesh) -> Mesh {
    let mut out = mesh.clone();
    for v in &mut out.vertices {
        v.pos[1] = -v.pos[1];
        v.normal[1] = -v.normal[1];
    }
    for t in out.indices.chunks_exact_mut(3) {
        t.swap(1, 2);
    }
    out
}

/// Coluna de latão torneada, simétrica, centrada na origem.
fn column_mesh() -> Mesh {
    let half: [(f32, f32); 13] = [
        (0.0, -0.845),
        (0.052, -0.845),
        (0.058, -0.828),
        (0.058, -0.812),
        (0.036, -0.796),
        (0.027, -0.770),
        (0.026, -0.560),
        (0.040, -0.520),
        (0.044, -0.485),
        (0.040, -0.450),
        (0.026, -0.415),
        (0.025, -0.060),
        (0.038, -0.030),
    ];
    let mut keys: Vec<(f32, f32)> = half.to_vec();
    keys.push((0.042, 0.0));
    for p in half.iter().rev() {
        keys.push((p.0, -p.1));
    }
    lathe(&smooth_profile(&keys, 3), 48, MAT_BRASS, 1.0)
}

/// Anel de latão (bezel) em torno de uma faixa circular.
fn bezel_ring(radius: f32, y: f32, half_h: f32) -> Mesh {
    let profile = smooth_profile(
        &[
            (radius - 0.018, y - half_h),
            (radius + 0.006, y - half_h * 0.55),
            (radius + 0.010, y),
            (radius + 0.006, y + half_h * 0.55),
            (radius - 0.018, y + half_h),
        ],
        3,
    );
    lathe(&profile, 96, MAT_BRASS, 1.0)
}

/// Malha estática opaca: tampas, colunas, bezels e fundo do reservatório.
pub fn static_opaque_mesh() -> Mesh {
    let mut mesh = Mesh::new();
    let cap = lathe(&cap_profile(), 128, MAT_WOOD, 3.0);
    mesh.append(&cap);
    mesh.append(&mirror_y(&cap));

    for sign in [-1.0f32, 1.0] {
        let (lo, hi) = if sign < 0.0 {
            (-0.925, -0.868)
        } else {
            (0.868, 0.925)
        };
        mesh.append(&lathe(&[(0.486, lo), (0.486, hi)], 96, MAT_INTERIOR, 1.0));
        mesh.append(&bezel_ring(0.512, sign * 0.932, 0.011));
        mesh.append(&bezel_ring(0.512, sign * 0.860, 0.011));
        mesh.append(&bezel_ring(0.235, sign * 0.776, 0.014));
    }

    // Três colunas: uma atrás, duas nas laterais frontais.
    let column = column_mesh();
    for deg in [180.0f32, 62.0, -62.0] {
        let a = deg.to_radians();
        let mut c = column.clone();
        translate(&mut c, [0.445 * a.sin(), 0.0, 0.445 * a.cos()]);
        mesh.append(&c);
    }

    mesh.append(&bezel_ring(0.052, 0.0, 0.020));
    mesh
}

/// Malha de vidro: bulbos com gargalo + faixas do reservatório.
pub fn glass_mesh() -> Mesh {
    let mut mesh = Mesh::new();
    let steps = 110;
    let mut profile = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let y = -0.845 + (i as f32 / steps as f32) * 1.69;
        profile.push((glass_radius(y), y));
    }
    mesh.append(&lathe(&profile, 128, MAT_GLASS, 1.0));
    for sign in [-1.0f32, 1.0] {
        let (lo, hi) = if sign < 0.0 {
            (-0.928, -0.865)
        } else {
            (0.865, 0.928)
        };
        mesh.append(&lathe(
            &[(0.496, lo), (0.500, (lo + hi) / 2.0), (0.496, hi)],
            96,
            MAT_GLASS,
            1.0,
        ));
    }
    mesh
}

// ---------------------------------------------------------------------
// Areia dinâmica (gerada por quadro).
// ---------------------------------------------------------------------

fn ellipsoid_volume_fraction(h: f32) -> f32 {
    let h = h.clamp(-1.0, 1.0);
    (2.0 + 3.0 * h - h * h * h) / 4.0
}

fn level_for_fraction(f: f32) -> f32 {
    let f = clamp01(f);
    let (mut lo, mut hi) = (-1.0f32, 1.0f32);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if ellipsoid_volume_fraction(mid) < f {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) / 2.0
}

fn perp_basis(u: V3) -> (V3, V3) {
    let a = if u[1].abs() < 0.9 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let e1 = normalize(cross(u, a));
    let e2 = cross(u, e1);
    (e1, e2)
}

fn ellipsoid_radius_along(d: V3) -> f32 {
    let q = (d[0] / BULB_AXES[0]).powi(2)
        + (d[1] / BULB_AXES[1]).powi(2)
        + (d[2] / BULB_AXES[2]).powi(2);
    1.0 / q.sqrt().max(1e-6)
}

fn clamp_inside_glass(p: V3) -> V3 {
    clamp_inside_glass_margin(p, 0.014)
}

fn clamp_inside_glass_margin(p: V3, margin: f32) -> V3 {
    let r_max = (glass_radius(p[1]) - margin).max(0.01);
    let r = (p[0] * p[0] + p[2] * p[2]).sqrt();
    if r > r_max {
        let s = r_max / r;
        [p[0] * s, p[1], p[2] * s]
    } else {
        p
    }
}

/// Um corpo de areia dentro de um bulbo: laterais ao longo do eixo da
/// gravidade + superfície livre nivelada (funil ou monte com cratera).
/// Retorna o nível (distância do centro ao longo de `up`).
#[allow(clippy::too_many_arguments)]
fn sand_body(
    mesh: &mut Mesh,
    center: V3,
    up: V3,
    fraction: f32,
    funnel: f32,
    mound: f32,
    flowing: bool,
    uprightness: f32,
) -> f32 {
    let h_support = ellipsoid_radius_along(up);
    let level_h = level_for_fraction(fraction);
    let level = level_h * h_support;
    if fraction < 0.004 {
        return level;
    }
    let (e1, e2) = perp_basis(up);
    let rx = ellipsoid_radius_along(e1) * 0.96;
    let ry = ellipsoid_radius_along(e2) * 0.96;
    let segments = 72usize;
    let rings = 22usize;

    let ring_point = |s: f32, j: usize| -> V3 {
        let a = (j as f32 / segments as f32) * TAU;
        let (sn, cs) = a.sin_cos();
        let rr = (1.0 - (s / h_support).powi(2)).max(0.0).sqrt();
        clamp_inside_glass(add(
            add(center, scale(up, s)),
            add(scale(e1, cs * rx * rr), scale(e2, sn * ry * rr)),
        ))
    };
    let side_normal = |p: V3| -> V3 {
        let d = sub(p, center);
        normalize([
            d[0] / (BULB_AXES[0] * BULB_AXES[0]),
            d[1] / (BULB_AXES[1] * BULB_AXES[1]),
            d[2] / (BULB_AXES[2] * BULB_AXES[2]),
        ])
    };

    let s_bottom = -h_support * 0.995;
    let mut ring_start = Vec::with_capacity(rings + 1);
    for i in 0..=rings {
        let t = i as f32 / rings as f32;
        let s = lerp(s_bottom, level, t.powf(0.8));
        ring_start.push(mesh.vertices.len() as u32);
        for j in 0..=segments {
            let p = ring_point(s, j);
            mesh.push(Vertex {
                pos: p,
                normal: side_normal(p),
                aux: [MAT_SAND, j as f32 / segments as f32, t, 0.0],
            });
        }
    }
    let ring = (segments + 1) as u32;
    for i in 0..rings {
        for j in 0..segments as u32 {
            let a = ring_start[i] + j;
            mesh.quad(a, a + 1, a + ring + 1, a + ring);
        }
    }

    // Superfície livre nivelada em relação à gravidade da tela.
    let surf_rings = 10usize;
    let depth = if flowing { 0.055 } else { 0.028 } * uprightness;
    let mound_h = 0.085 * uprightness * smoothstep(0.02, 0.25, fraction);
    let crater = if flowing { 0.030 } else { 0.010 } * uprightness;
    let disp = |rho: f32| -> f32 {
        funnel * (-depth * (1.0 - rho * rho).powi(2))
            + mound * (mound_h * (1.0 - rho).powf(1.6) - crater * (-(rho / 0.16).powi(2)).exp())
    };
    let mut surf_start = Vec::with_capacity(surf_rings + 1);
    for i in 0..=surf_rings {
        let rho = i as f32 / surf_rings as f32;
        surf_start.push(mesh.vertices.len() as u32);
        for j in 0..=segments {
            let a = (j as f32 / segments as f32) * TAU;
            let (sn, cs) = a.sin_cos();
            let rr = (1.0 - level_h * level_h).max(0.0).sqrt();
            let radial = add(scale(e1, cs * rx * rr), scale(e2, sn * ry * rr));
            let p = clamp_inside_glass(add(
                add(center, scale(up, level + disp(rho))),
                scale(radial, rho),
            ));
            let slope = (disp((rho + 0.02).min(1.0)) - disp((rho - 0.02).max(0.0))) / 0.04;
            let r_dir = normalize(add(scale(e1, cs), scale(e2, sn)));
            mesh.push(Vertex {
                pos: p,
                normal: normalize(sub(up, scale(r_dir, slope * 0.35))),
                aux: [MAT_SAND, j as f32 / segments as f32, rho, 0.0],
            });
        }
    }
    for i in 0..surf_rings {
        for j in 0..segments as u32 {
            let a = surf_start[i] + j;
            mesh.quad(a, a + ring, a + ring + 1, a + 1);
        }
    }
    level
}

/// Areia do reservatório numa tampa: cilindro atrás da faixa de vidro,
/// cortado pelo plano de nível da gravidade. Colunas inteiramente
/// acima do nível (ex.: deitada) encolhem para trás do fundo escuro.
fn reservoir_sand(mesh: &mut Mesh, cap_sign: f32, up: V3, height_fraction: f32) {
    if height_fraction < 0.01 {
        return;
    }
    let (y_lo, y_hi) = if cap_sign < 0.0 {
        (-0.924, -0.869)
    } else {
        (0.869, 0.924)
    };
    let center_y = (y_lo + y_hi) / 2.0;
    let band_h = y_hi - y_lo;
    let radius = 0.491;
    // Plano de nível dot(p, up) = level.
    let extent = up[1].abs() * band_h / 2.0 + up[0].abs() * radius;
    let level = center_y * up[1] + (2.0 * clamp01(height_fraction) - 1.0) * extent * 0.92;

    let segments = 96usize;
    let rows = 6usize;
    let mut starts = Vec::with_capacity(rows + 1);
    for i in 0..=rows {
        let t = i as f32 / rows as f32;
        starts.push(mesh.vertices.len() as u32);
        for j in 0..=segments {
            let a = (j as f32 / segments as f32) * TAU;
            let (sn, cs) = a.sin_cos();
            let x = radius * sn;
            // y da borda superior da areia nesta coluna.
            let y_edge = if up[1].abs() > 0.08 {
                ((level - x * up[0]) / up[1]).clamp(y_lo, y_hi)
            } else {
                y_hi
            };
            let y_bottom = if up[1] >= 0.0 { y_lo } else { y_hi };
            let y = lerp(y_bottom, y_edge, t);
            // Coluna toda acima do nível: esconde atrás do fundo.
            let d_min = x * up[0] + (y_lo * up[1]).min(y_hi * up[1]);
            let hide = smoothstep(level, level + 0.06, d_min);
            let r = lerp(radius, 0.483, hide);
            mesh.push(Vertex {
                pos: [r * sn, y, r * cs],
                normal: normalize([sn, 0.0, cs]),
                aux: [MAT_SAND, j as f32 / segments as f32, t, 0.0],
            });
        }
    }
    let ring = (segments + 1) as u32;
    for i in 0..rows {
        for j in 0..segments as u32 {
            let a = starts[i] + j;
            if up[1] >= 0.0 {
                mesh.quad(a, a + 1, a + ring + 1, a + ring);
            } else {
                mesh.quad(a, a + ring, a + ring + 1, a + 1);
            }
        }
    }
}

/// Filete de areia caindo pelo gargalo, ao longo da gravidade.
fn stream(mesh: &mut Mesh, down: V3, end_t: f32, radius_scale: f32) {
    if end_t <= 0.02 || radius_scale <= 0.01 {
        return;
    }
    let (e1, e2) = perp_basis(down);
    let segments = 20usize;
    let rings = 16usize;
    let mut starts = Vec::with_capacity(rings + 1);
    for i in 0..=rings {
        let t = i as f32 / rings as f32;
        let dist = end_t * t.powf(1.35);
        let center = scale(down, dist);
        let r = radius_scale * lerp(0.0085, 0.0042, t) * (1.0 + 0.5 * (-(t / 0.08).powi(2)).exp());
        starts.push(mesh.vertices.len() as u32);
        for j in 0..=segments {
            let a = (j as f32 / segments as f32) * TAU;
            let (sn, cs) = a.sin_cos();
            let dir = add(scale(e1, cs), scale(e2, sn));
            mesh.push(Vertex {
                pos: clamp_inside_glass_margin(add(center, scale(dir, r)), 0.004),
                normal: dir,
                aux: [MAT_SAND, j as f32 / segments as f32, t, 1.0],
            });
        }
    }
    let ring = (segments + 1) as u32;
    for i in 0..rings {
        for j in 0..segments as u32 {
            let a = starts[i] + j;
            mesh.quad(a, a + 1, a + ring + 1, a + ring);
        }
    }
}

/// Resultado da geração de areia de um quadro.
pub struct SandGeometry {
    pub mesh: Mesh,
    /// Distância do gargalo até a superfície do monte (partículas).
    pub stream_end_t: f32,
    /// Direção da gravidade no espaço do objeto.
    pub down: V3,
}

/// Gera toda a areia do quadro. `sand_top` é o bulbo visualmente
/// superior; as quantidades por bulbo do objeto são interpoladas com
/// cos θ para a virada não ter saltos (deitada: metade em cada bulbo).
pub fn sand_mesh(scene: &SceneState) -> SandGeometry {
    let theta = scene.rotation_rad + scene.tilt_rad + scene.wobble_rad;
    let (sin_t, cos_t) = theta.sin_cos();
    let up: V3 = [sin_t, cos_t, 0.0];
    let down: V3 = [-sin_t, -cos_t, 0.0];
    let uprightness = cos_t.abs();

    let amount = clamp01(scene.sand_amount);
    let top_frac = clamp01(scene.sand_top);
    // Fase cheia ocupa ~88% do volume do bulbo (sobra ar sob a tampa).
    let source = amount * top_frac * 0.88;
    let receiving = amount * (1.0 - top_frac) * 0.88;
    let w_top = smoothstep(-0.85, 0.85, cos_t);
    let frac_plus = lerp(receiving, source, w_top);
    let frac_minus = lerp(source, receiving, w_top);

    let mut mesh = Mesh::new();
    let level_plus = sand_body(
        &mut mesh,
        [0.0, BULB_CENTER_Y, 0.0],
        up,
        frac_plus,
        w_top,
        1.0 - w_top,
        scene.flowing,
        uprightness,
    );
    let level_minus = sand_body(
        &mut mesh,
        [0.0, -BULB_CENTER_Y, 0.0],
        up,
        frac_minus,
        1.0 - w_top,
        w_top,
        scene.flowing,
        uprightness,
    );

    // Reservatório na tampa visualmente inferior; transfere na virada.
    let reservoir = 1.0 - amount;
    reservoir_sand(&mut mesh, -1.0, up, reservoir * w_top);
    reservoir_sand(&mut mesh, 1.0, up, reservoir * (1.0 - w_top));

    let (recv_center, recv_level) = if cos_t >= 0.0 {
        ([0.0, -BULB_CENTER_Y, 0.0], level_minus)
    } else {
        ([0.0, BULB_CENTER_Y, 0.0], level_plus)
    };
    let impact = add(recv_center, scale(up, recv_level + 0.05 * uprightness));
    let stream_end_t = dot(impact, down).max(0.0);
    if scene.flowing {
        stream(
            &mut mesh,
            down,
            stream_end_t,
            smoothstep(0.55, 0.92, uprightness),
        );
    }

    SandGeometry {
        mesh,
        stream_end_t,
        down,
    }
}

/// Meia-largura e meia-altura do objeto girado no plano da tela.
pub fn rotated_half_extents(theta: f32) -> (f32, f32) {
    let (s, c) = theta.sin_cos();
    let (s, c) = (s.abs(), c.abs());
    (
        CAP_RADIUS * c + HALF_HEIGHT * s,
        CAP_RADIUS * s + HALF_HEIGHT * c,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    fn scene(rotation: f32, amount: f32, top: f32, flowing: bool) -> SceneState {
        SceneState {
            rotation_rad: rotation,
            sand_amount: amount,
            sand_top: top,
            flowing,
            ..Default::default()
        }
    }

    #[test]
    fn static_meshes_are_well_formed() {
        for mesh in [static_opaque_mesh(), glass_mesh()] {
            assert!(!mesh.vertices.is_empty());
            assert_eq!(mesh.indices.len() % 3, 0);
            let n = mesh.vertices.len() as u32;
            assert!(mesh.indices.iter().all(|&i| i < n));
            for v in &mesh.vertices {
                assert!(v.pos.iter().all(|x| x.is_finite()));
                let l = len(v.normal);
                assert!((l - 1.0).abs() < 0.05, "normal não unitária: {l}");
            }
        }
    }

    #[test]
    fn glass_neck_is_narrow_and_bulbs_wide() {
        assert!(glass_radius(0.0) < 0.06);
        assert!(glass_radius(BULB_CENTER_Y) > 0.33);
        assert!(glass_radius(-BULB_CENTER_Y) > 0.33);
    }

    #[test]
    fn sand_stays_inside_glass() {
        for rot in [0.0, PI, PI / 2.0, 0.7, 2.4] {
            let g = sand_mesh(&scene(rot, 1.0, 0.6, true));
            assert!(!g.mesh.vertices.is_empty(), "sem areia em rot={rot}");
            for v in &g.mesh.vertices {
                assert!(v.pos.iter().all(|x| x.is_finite()));
                let r = (v.pos[0] * v.pos[0] + v.pos[2] * v.pos[2]).sqrt();
                if v.pos[1].abs() < 0.85 {
                    assert!(
                        r <= glass_radius(v.pos[1]) + 0.005,
                        "areia fora do vidro: rot={rot} pos={:?} r={r}",
                        v.pos
                    );
                } else {
                    assert!(r < 0.5, "reservatório fora da tampa: {:?}", v.pos);
                }
            }
        }
    }

    #[test]
    fn flipped_source_sand_is_in_object_lower_bulb() {
        let g = sand_mesh(&scene(PI, 1.0, 1.0, false));
        let bulb: Vec<_> = g
            .mesh
            .vertices
            .iter()
            .filter(|v| v.pos[1].abs() < 0.85)
            .collect();
        assert!(!bulb.is_empty());
        let mean_y: f32 = bulb.iter().map(|v| v.pos[1]).sum::<f32>() / bulb.len() as f32;
        assert!(mean_y < -0.15, "areia deveria estar em y<0, média {mean_y}");
    }

    #[test]
    fn reservoir_appears_in_visual_bottom_cap() {
        for (rot, expect_sign) in [(0.0, -1.0f32), (PI, 1.0f32)] {
            let g = sand_mesh(&scene(rot, 0.2, 1.0, false));
            let res: Vec<_> = g
                .mesh
                .vertices
                .iter()
                .filter(|v| v.pos[1].abs() > 0.85)
                .collect();
            assert!(!res.is_empty(), "sem reservatório em rot={rot}");
            assert!(
                res.iter().all(|v| v.pos[1] * expect_sign > 0.0),
                "reservatório na tampa errada em rot={rot}"
            );
        }
    }

    #[test]
    fn level_inversion_round_trips() {
        for f in [0.0, 0.1, 0.25, 0.5, 0.75, 0.9, 1.0] {
            let h = level_for_fraction(f);
            assert!((ellipsoid_volume_fraction(h) - f).abs() < 0.01);
        }
    }

    #[test]
    fn lying_sand_pools_to_visual_bottom_side() {
        let g = sand_mesh(&scene(PI / 2.0, 1.0, 0.5, false));
        let bulb: Vec<_> = g
            .mesh
            .vertices
            .iter()
            .filter(|v| v.pos[1].abs() < 0.85)
            .collect();
        let mean_x: f32 = bulb.iter().map(|v| v.pos[0]).sum::<f32>() / bulb.len() as f32;
        assert!(
            mean_x < -0.03,
            "poça deveria pender para -x, média {mean_x}"
        );
    }
}
