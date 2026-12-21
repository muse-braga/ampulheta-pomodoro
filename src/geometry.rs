//! Geometria procedural da ampulheta.
//!
//! Espaço do objeto: eixo Y vertical (0 = em pé), altura total ~2.0
//! (y de -1.0 a 1.0). Desenho de referência (foto do Matheus): placas
//! quadradas de madeira no topo e na base, quatro hastes finas de
//! metal preto fosco nos cantos com porcas acima e pés abaixo, bulbos
//! de vidro em gota com gargalo fino e areia preta. O reservatório da
//! areia excedente vira uma janelinha discreta na face frontal de cada
//! placa, com o nível visível.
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
pub const MAT_BLACK_METAL: f32 = 1.0;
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

pub const PLATE_HALF: f32 = 0.46;
pub const HALF_HEIGHT: f32 = 1.0;
pub const BULB_CENTER_Y: f32 = 0.43;
/// Centro das placas de madeira (espessura 0.09: 0.86..0.95).
pub const PLATE_CENTER_Y: f32 = 0.905;
/// Posição das hastes nos cantos das placas.
pub const ROD_OFFSET: f32 = 0.365;
/// Semieixos do elipsoide que aproxima o interior de cada bulbo.
const BULB_AXES: V3 = [0.305, 0.405, 0.305];

/// Raio externo do vidro em função de y (simétrico): bulbos em gota,
/// largos no terço externo e afunilando até o gargalo fino.
pub fn glass_radius(y: f32) -> f32 {
    let keys: [(f32, f32); 12] = [
        (0.0, 0.038),
        (0.05, 0.046),
        (0.11, 0.088),
        (0.19, 0.162),
        (0.27, 0.246),
        (0.36, 0.306),
        (0.46, 0.333),
        (0.56, 0.329),
        (0.66, 0.296),
        (0.75, 0.236),
        (0.815, 0.168),
        (0.86, 0.150),
    ];
    let t = y.abs();
    if t >= keys[11].0 {
        return keys[11].1;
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
// Peças estáticas: placas, hastes, porcas, pés, vidro.
// ---------------------------------------------------------------------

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

/// Contorno de retângulo arredondado no plano XZ (sentido anti-horário
/// visto de cima), com normais laterais por ponto.
fn rounded_rect_points(half: f32, radius: f32, corner_steps: usize) -> Vec<(f32, f32, f32, f32)> {
    let mut pts = Vec::new();
    let c = half - radius;
    for (cx, cz, a0) in [
        (c, c, 0.0f32),
        (-c, c, std::f32::consts::FRAC_PI_2),
        (-c, -c, std::f32::consts::PI),
        (c, -c, 3.0 * std::f32::consts::FRAC_PI_2),
    ] {
        for i in 0..=corner_steps {
            let a = a0 + (i as f32 / corner_steps as f32) * std::f32::consts::FRAC_PI_2;
            let (sn, cs) = a.sin_cos();
            // x = cx + r*cos, z = cz + r*sin percorre o contorno.
            pts.push((cx + radius * cs, cz + radius * sn, cs, sn));
        }
    }
    pts
}

/// Placa quadrada de madeira com cantos arredondados e chanfro nas
/// bordas superior e inferior, centrada em `center_y`.
fn plate_mesh(center_y: f32) -> Mesh {
    let half_t = 0.045;
    // Camadas (y relativo, recuo do contorno): chanfro de 0.014.
    let layers = [
        (-half_t, 0.014f32),
        (-half_t + 0.012, 0.0),
        (half_t - 0.012, 0.0),
        (half_t, 0.014),
    ];
    let mut mesh = Mesh::new();
    let mut ring_start = Vec::new();
    let mut perimeter = 0.0f32;
    for (dy, inset) in layers {
        let pts = rounded_rect_points(PLATE_HALF - inset, 0.045, 6);
        ring_start.push(mesh.vertices.len() as u32);
        let n = pts.len();
        for (i, (x, z, nx, nz)) in pts.iter().enumerate() {
            if dy == layers[1].0 && i > 0 {
                let (px, pz, _, _) = pts[i - 1];
                perimeter += ((x - px).powi(2) + (z - pz).powi(2)).sqrt();
            }
            mesh.push(Vertex {
                pos: [*x, center_y + dy, *z],
                normal: normalize([*nx, 0.0, *nz]),
                aux: [MAT_WOOD, perimeter, center_y + dy, 0.0],
            });
        }
        let _ = n;
    }
    let ring = (rounded_rect_points(PLATE_HALF, 0.045, 6).len()) as u32;
    for l in 0..layers.len() - 1 {
        for j in 0..ring {
            let a = ring_start[l] + j;
            let b = ring_start[l] + (j + 1) % ring;
            mesh.quad(a, a + ring, b + ring, b);
        }
    }
    // Tampas superior e inferior (leque a partir do centro).
    for (layer, sign) in [(0usize, -1.0f32), (layers.len() - 1, 1.0f32)] {
        let inset = layers[layer].1;
        let pts = rounded_rect_points(PLATE_HALF - inset, 0.045, 6);
        let center = mesh.push(Vertex {
            pos: [0.0, center_y + layers[layer].0, 0.0],
            normal: [0.0, sign, 0.0],
            aux: [MAT_WOOD, 0.0, 0.0, 0.0],
        });
        let start = mesh.vertices.len() as u32;
        for (x, z, _, _) in &pts {
            mesh.push(Vertex {
                pos: [*x, center_y + layers[layer].0, *z],
                normal: [0.0, sign, 0.0],
                aux: [MAT_WOOD, *x, *z, 0.0],
            });
        }
        let n = pts.len() as u32;
        for j in 0..n {
            let a = start + j;
            let b = start + (j + 1) % n;
            if sign > 0.0 {
                mesh.tri(center, b, a);
            } else {
                mesh.tri(center, a, b);
            }
        }
    }
    mesh
}

/// Caixa alinhada aos eixos (moldura/fundo da janelinha do reservatório).
fn box_mesh(min: V3, max: V3, material: f32) -> Mesh {
    let mut mesh = Mesh::new();
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        (
            [0.0, 0.0, 1.0],
            [
                [min[0], min[1], max[2]],
                [max[0], min[1], max[2]],
                [max[0], max[1], max[2]],
                [min[0], max[1], max[2]],
            ],
        ),
        (
            [0.0, 0.0, -1.0],
            [
                [max[0], min[1], min[2]],
                [min[0], min[1], min[2]],
                [min[0], max[1], min[2]],
                [max[0], max[1], min[2]],
            ],
        ),
        (
            [1.0, 0.0, 0.0],
            [
                [max[0], min[1], max[2]],
                [max[0], min[1], min[2]],
                [max[0], max[1], min[2]],
                [max[0], max[1], max[2]],
            ],
        ),
        (
            [-1.0, 0.0, 0.0],
            [
                [min[0], min[1], min[2]],
                [min[0], min[1], max[2]],
                [min[0], max[1], max[2]],
                [min[0], max[1], min[2]],
            ],
        ),
        (
            [0.0, 1.0, 0.0],
            [
                [min[0], max[1], max[2]],
                [max[0], max[1], max[2]],
                [max[0], max[1], min[2]],
                [min[0], max[1], min[2]],
            ],
        ),
        (
            [0.0, -1.0, 0.0],
            [
                [min[0], min[1], min[2]],
                [max[0], min[1], min[2]],
                [max[0], min[1], max[2]],
                [min[0], min[1], max[2]],
            ],
        ),
    ];
    for (normal, corners) in faces {
        let base = mesh.vertices.len() as u32;
        for pos in corners {
            mesh.push(Vertex {
                pos,
                normal,
                aux: [material, pos[0], pos[1], 0.0],
            });
        }
        mesh.quad(base, base + 1, base + 2, base + 3);
    }
    mesh
}

/// Janelinha do reservatório na face frontal de uma placa: fundo
/// escuro recuado e moldura fina de metal preto. A areia dinâmica é
/// desenhada logo à frente do fundo (ver `reservoir_sand`).
fn reservoir_window(sign: f32) -> Mesh {
    let cy = sign * PLATE_CENTER_Y;
    let (x0, x1) = (-0.22, 0.22);
    let (y0, y1) = (cy - 0.019, cy + 0.019);
    let mut mesh = Mesh::new();
    // Fundo escuro.
    mesh.append(&box_mesh(
        [x0, y0, PLATE_HALF - 0.004],
        [x1, y1, PLATE_HALF + 0.0015],
        MAT_INTERIOR,
    ));
    // Moldura: quatro barras finas.
    let t = 0.005;
    let z0 = PLATE_HALF + 0.0015;
    let z1 = PLATE_HALF + 0.006;
    mesh.append(&box_mesh(
        [x0 - t, y1, z0],
        [x1 + t, y1 + t, z1],
        MAT_BLACK_METAL,
    ));
    mesh.append(&box_mesh(
        [x0 - t, y0 - t, z0],
        [x1 + t, y0, z1],
        MAT_BLACK_METAL,
    ));
    mesh.append(&box_mesh([x0 - t, y0, z0], [x0, y1, z1], MAT_BLACK_METAL));
    mesh.append(&box_mesh([x1, y0, z0], [x1 + t, y1, z1], MAT_BLACK_METAL));
    mesh
}

/// Haste fina de metal preto com porca em cima e pé embaixo,
/// posicionada num canto (x, z).
fn rod_mesh(x: f32, z: f32) -> Mesh {
    let mut mesh = Mesh::new();
    let shaft = lathe(&[(0.019, -0.985), (0.019, 0.985)], 24, MAT_BLACK_METAL, 1.0);
    let mut shaft = shaft;
    translate(&mut shaft, [x, 0.0, z]);
    mesh.append(&shaft);
    // Porca/cabeça acima da placa superior.
    let nut_profile = smooth_profile(
        &[
            (0.0, 0.948),
            (0.033, 0.948),
            (0.036, 0.966),
            (0.030, 0.988),
            (0.016, 0.998),
            (0.0, 1.0),
        ],
        3,
    );
    let mut nut = lathe(&nut_profile, 24, MAT_BLACK_METAL, 1.0);
    translate(&mut nut, [x, 0.0, z]);
    mesh.append(&nut);
    // Pé abaixo da placa inferior (espelho da porca).
    let mut foot = mirror_y(&lathe(&nut_profile, 24, MAT_BLACK_METAL, 1.0));
    translate(&mut foot, [x, 0.0, z]);
    mesh.append(&foot);
    // Arruelas onde a haste atravessa as placas.
    for sign in [-1.0f32, 1.0] {
        let cy = sign * PLATE_CENTER_Y;
        let washer = lathe(
            &[
                (0.019, cy - sign * 0.052),
                (0.034, cy - sign * 0.046),
                (0.034, cy - sign * 0.038),
                (0.019, cy - sign * 0.034),
            ],
            24,
            MAT_BLACK_METAL,
            1.0,
        );
        let mut washer = washer;
        translate(&mut washer, [x, 0.0, z]);
        mesh.append(&washer);
    }
    mesh
}

/// Disco preto de vedação onde o bulbo encosta na placa.
fn gasket_mesh(sign: f32) -> Mesh {
    let (lo, hi) = if sign < 0.0 {
        (-0.862, -0.838)
    } else {
        (0.838, 0.862)
    };
    lathe(
        &smooth_profile(
            &[
                (0.0, lo),
                (0.150, lo),
                (0.168, (lo + hi) / 2.0),
                (0.150, hi),
                (0.0, hi),
            ],
            3,
        ),
        64,
        MAT_BLACK_METAL,
        1.0,
    )
}

/// Malha estática opaca: placas, hastes, porcas, pés, vedações e
/// janelinhas do reservatório.
pub fn static_opaque_mesh() -> Mesh {
    let mut mesh = Mesh::new();
    mesh.append(&plate_mesh(-PLATE_CENTER_Y));
    mesh.append(&plate_mesh(PLATE_CENTER_Y));
    for sx in [-1.0f32, 1.0] {
        for sz in [-1.0f32, 1.0] {
            mesh.append(&rod_mesh(sx * ROD_OFFSET, sz * ROD_OFFSET));
        }
    }
    mesh.append(&gasket_mesh(-1.0));
    mesh.append(&gasket_mesh(1.0));
    mesh.append(&reservoir_window(-1.0));
    mesh.append(&reservoir_window(1.0));
    mesh
}

/// Malha de vidro: bulbos em gota com gargalo fino.
pub fn glass_mesh() -> Mesh {
    let mut mesh = Mesh::new();
    let steps = 130;
    let mut profile = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let y = -0.86 + (i as f32 / steps as f32) * 1.72;
        profile.push((glass_radius(y), y));
    }
    mesh.append(&lathe(&profile, 128, MAT_GLASS, 1.0));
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

/// Areia do reservatório na janelinha frontal de uma placa, cortada
/// pelo plano de nível da gravidade. Colunas inteiramente acima do
/// nível recuam para trás da face da placa e somem.
fn reservoir_sand(mesh: &mut Mesh, cap_sign: f32, up: V3, height_fraction: f32) {
    if height_fraction < 0.01 {
        return;
    }
    let cy = cap_sign * PLATE_CENTER_Y;
    let (x0, x1) = (-0.216, 0.216);
    let (y0, y1) = (cy - 0.016, cy + 0.016);
    // Plano de nível dot(p, up) = level sobre o retângulo da janela.
    let corners = [(x0, y0), (x0, y1), (x1, y0), (x1, y1)];
    let dots: Vec<f32> = corners.iter().map(|(x, y)| x * up[0] + y * up[1]).collect();
    let d_min = dots.iter().copied().fold(f32::INFINITY, f32::min);
    let d_max = dots.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let level = lerp(d_min, d_max, clamp01(height_fraction));

    let cols = 28usize;
    let rows = 5usize;
    let mut starts = Vec::with_capacity(rows + 1);
    for i in 0..=rows {
        let t = i as f32 / rows as f32;
        starts.push(mesh.vertices.len() as u32);
        for j in 0..=cols {
            let x = lerp(x0, x1, j as f32 / cols as f32);
            // Borda superior da areia nesta coluna.
            let y_edge = if up[1].abs() > 0.08 {
                ((level - x * up[0]) / up[1]).clamp(y0, y1)
            } else if x * up[0] <= level {
                y1
            } else {
                y0
            };
            let y_bottom = if up[1] >= 0.0 { y0 } else { y1 };
            let y = lerp(y_bottom, y_edge, t);
            // Coluna toda acima do nível: esconde atrás da placa.
            let col_min = x * up[0] + (y0 * up[1]).min(y1 * up[1]);
            let hide = smoothstep(level, level + 0.02, col_min);
            let z = lerp(PLATE_HALF + 0.0035, PLATE_HALF - 0.01, hide);
            mesh.push(Vertex {
                pos: [x, y, z],
                normal: [0.0, 0.0, 1.0],
                aux: [MAT_SAND, j as f32 / cols as f32, t, 0.0],
            });
        }
    }
    let ring = (cols + 1) as u32;
    for i in 0..rows {
        for j in 0..cols as u32 {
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
        PLATE_HALF * c + HALF_HEIGHT * s,
        PLATE_HALF * s + HALF_HEIGHT * c,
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
        assert!(glass_radius(BULB_CENTER_Y) > 0.32);
        assert!(glass_radius(-BULB_CENTER_Y) > 0.32);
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
                    assert!(r < 0.56, "reservatório fora da placa: {:?}", v.pos);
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
