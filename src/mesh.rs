//! Mesh loading, sampling and rendering helpers.
//! Everything here is written from scratch: OBJ/PLY parsing, a small BVH for
//! surface picking, and the procedural study meshes that ship with the app.

use macroquad::prelude::*;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

/// Resultado de la auto retopología por shrinkwrap.
pub struct AutoRetopo {
    /// (posición ya desplazada sobre RETOPO_LIFT, normal)
    pub verts: Vec<(Vec3, Vec3)>,
    /// Quads; los triángulos se codifican como quads con v[3] == v[2].
    pub faces: Vec<[u32; 4]>,
}

/// Medidas de calidad de una malla automática: alargamiento medio y máximo de
/// las caras, y cuántas quedan plegadas respecto a la superficie real. Sirve
/// para aceptar o descartar el paso de relajado.
fn auto_mesh_quality(verts: &[(Vec3, Vec3)], faces: &[[u32; 4]], high: &TriMesh) -> (f32, f32, usize) {
    if faces.is_empty() {
        return (f32::INFINITY, f32::INFINITY, usize::MAX);
    }
    let mut sum = 0.0f32;
    let mut worst = 0.0f32;
    let mut folded = 0usize;
    for f in faces {
        let edges = if f[2] == f[3] { 3 } else { 4 };
        let mut e_min = f32::INFINITY;
        let mut e_max = 0.0f32;
        for k in 0..edges {
            let a = verts[f[k] as usize].0;
            let b = verts[f[(k + 1) % edges] as usize].0;
            let l = (b - a).length();
            e_min = e_min.min(l);
            e_max = e_max.max(l);
        }
        let aspect = if e_min > 1e-6 { e_max / e_min } else { 100.0 };
        sum += aspect;
        worst = worst.max(aspect);
        let a = verts[f[0] as usize].0;
        let b = verts[f[1] as usize].0;
        let c = verts[f[2] as usize].0;
        let d = verts[f[3] as usize].0;
        let centroid = (a + b + c + d) * 0.25;
        let n = (b - a).cross(c - a);
        if n.length_squared() < 1e-16 {
            folded += 1;
        } else if let Some(hit) = high.closest_point(centroid) {
            if n.normalize().dot(hit.normal) < 0.35 {
                folded += 1;
            }
        }
    }
    (sum / faces.len() as f32, worst, folded)
}

/// Caja envolvente de la malla de referencia.
fn mesh_bounds(high: &TriMesh) -> Option<(Vec3, Vec3)> {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for p in &high.positions {
        min = min.min(*p);
        max = max.max(*p);
    }
    if min.is_finite() { Some((min, max)) } else { None }
}

/// Refleja un punto o un vector respecto al plano del eje dado.
fn mirror_point(p: Vec3, axis: usize, center: Vec3) -> Vec3 {
    let mut q = p;
    let c = match axis { 0 => center.x, 1 => center.y, _ => center.z };
    match axis {
        0 => q.x = 2.0 * c - q.x,
        1 => q.y = 2.0 * c - q.y,
        _ => q.z = 2.0 * c - q.z,
    }
    q
}

fn mirror_vector(v: Vec3, axis: usize) -> Vec3 {
    let mut q = v;
    match axis {
        0 => q.x = -q.x,
        1 => q.y = -q.y,
        _ => q.z = -q.z,
    }
    q
}

/// Fuerza simetría exacta: empareja each vértice con su reflejo y coloca la
/// pareja en el punto medio reflejado, pegado a la superficie.
fn enforce_auto_symmetry(out: &mut AutoRetopo, axis: usize, center: Vec3, high: &TriMesh, tol: f32) {
    let n = out.verts.len();
    let coord = |p: Vec3| match axis { 0 => p.x, 1 => p.y, _ => p.z };
    let plane = coord(center);
    let mut partner: Vec<Option<usize>> = vec![None; n];
    for i in 0..n {
        if partner[i].is_some() { continue; }
        let ci = coord(out.verts[i].0);
        let on_plane = (ci - plane).abs() <= tol;
        let target = mirror_point(out.verts[i].0, axis, center);
        let mut best: Option<(usize, f32)> = None;
        for j in (i + 1)..n {
            if partner[j].is_some() { continue; }
            let cj = coord(out.verts[j].0);
            // La pareja debe estar al otro lado del plano. Emparejar dos
            // vertices del mismo lado colapsa aristas y desordena las lineas.
            if !on_plane && (cj - plane).abs() > tol && (ci - plane).signum() == (cj - plane).signum() {
                continue;
            }
            let d = out.verts[j].0.distance(target);
            if best.map(|(_, bd)| d < bd).unwrap_or(true) {
                best = Some((j, d));
            }
        }
        let Some((j, d)) = best else { continue };
        if d > tol { continue; }
        let mid = (out.verts[i].0 + mirror_point(out.verts[j].0, axis, center)) * 0.5;
        for (idx, p) in [(i, mid), (j, mirror_point(mid, axis, center))] {
            if let Some(hit) = high.closest_point(p) {
                let normal = hit.normal.normalize_or_zero();
                out.verts[idx].0 = hit.pos + normal * RETOPO_LIFT;
                out.verts[idx].1 = hit.normal;
            }
        }
        partner[i] = Some(j);
        partner[j] = Some(i);
    }
    for i in 0..n {
        if let Some(j) = partner[i] {
            if i < j {
                out.verts[j].1 = mirror_vector(out.verts[i].1, axis);
            }
        }
    }
}

/// Última proyección: ningún vértice puede quedar separado del modelo.
fn snap_auto_to_surface(out: &mut AutoRetopo, high: &TriMesh) {
    for (p, n) in &mut out.verts {
        if let Some(hit) = high.closest_point(*p) {
            let normal = hit.normal.normalize_or_zero();
            *p = hit.pos + normal * RETOPO_LIFT;
            *n = hit.normal;
        }
    }
}

/// Descarta caras con índices repetidos o duplicados: son las "caras raras".
fn clean_auto_faces(out: &mut AutoRetopo) {
    let mut seen = std::collections::HashSet::new();
    out.faces.retain(|f| {
        let edges = if f[2] == f[3] { 3 } else { 4 };
        let mut unique = std::collections::HashSet::new();
        for k in 0..edges {
            if !unique.insert(f[k]) {
                return false;
            }
        }
        let mut key: Vec<u32> = f[..edges].to_vec();
        key.sort_unstable();
        seen.insert(key)
    });
}

/// Remate común de la auto malla: simetría, pegado final y limpieza de caras.
fn finish_auto(
    out: &mut AutoRetopo,
    high: &TriMesh,
    mirror_axis: Option<usize>,
    center: Vec3,
    tol: f32,
) {
    if let Some(axis) = mirror_axis {
        enforce_auto_symmetry(out, axis, center, high, tol);
    }
    snap_auto_to_surface(out, high);
    clean_auto_faces(out);
}

/// Auto retopología simple por shrinkwrap: proyecta una esfera UV sobre la
/// malla de referencia y genera una malla quad dominante ajustada a la forma.
/// Funciona mejor en formas redondeadas (cabezas, bultos suaves). En cavidades
/// profundas el resultado puede atravesar la malla: es una v1 deliberadamente simple.
pub fn auto_remesh(high: &TriMesh, lat_rings: usize, lon_segs: usize) -> Result<AutoRetopo, String> {
    auto_remesh_with_symmetry(high, lat_rings, lon_segs, None)
}

/// Igual que `auto_remesh`, pero con simetría exacta opcional respecto al eje
/// (0 = X, 1 = Y, 2 = Z), usando el centro de la caja envolvente como plano.
pub fn auto_remesh_with_symmetry(
    high: &TriMesh,
    lat_rings: usize,
    lon_segs: usize,
    mirror_axis: Option<usize>,
) -> Result<AutoRetopo, String> {
    if lat_rings < 3 || lon_segs < 3 {
        return Err("pocas divisiones".to_string());
    }
    let (min_b, max_b) = mesh_bounds(high).ok_or("malla sin vertices")?;
    let center = (min_b + max_b) * 0.5;
    let extent = (max_b - min_b).max_element().max(1e-6);
    let tol = extent * 0.02;
    // Anillos, arandelas y toros: proyectar una esfera dejaria los polos
    // dentro del agujero y amontonaria vertices en el interior. Si se detecta
    // un agujero que atraviesa la pieza se genera una malla de toro limpia.
    if let Some((axis, ring_center, ring_r, tube_r, half_h)) = detect_ring(high) {
        let around = lon_segs.max(8);
        let tube_segs =
            ((around as f32 * tube_r / ring_r).round() as usize).clamp(6, 32);
        let mut out = auto_remesh_ring(
            high, axis, ring_center, ring_r, tube_r, half_h, around, tube_segs,
        );
        finish_auto(&mut out, high, mirror_axis, ring_center, tol);
        return Ok(out);
    }
    let normalize = |theta_deg: f32, phi_deg: f32| -> Vec3 {
        let theta = theta_deg.to_radians();
        let phi = phi_deg.to_radians();
        let c = theta.cos();
        vec3(c * phi.cos(), theta.sin(), c * phi.sin())
    };
    let snap = |dir: Vec3| -> (Vec3, Vec3) {
        let d = dir.normalize_or_zero();
        // Se lanza desde fuera de la caja envolvente hacia el centro del modelo,
        // no desde el origen: asi funciona también con mallas descentradas.
        let o = center + d * extent * 2.0;
        if let Some(hit) = high.raycast(o, -d) {
            (hit.pos + hit.normal * RETOPO_LIFT, hit.normal)
        } else {
            high.closest_point(center + d * extent * 0.5)
                .map(|h| (h.pos + h.normal * RETOPO_LIFT, h.normal))
                .unwrap_or((center + d * extent * 0.5, vec3(0.0, 1.0, 0.0)))
        }
    };
    let lat0 = -80.0f32;
    let lat_n = 80.0f32;
    let mut verts: Vec<(Vec3, Vec3)> = Vec::with_capacity(2 + lat_rings * lon_segs);
    // Los dos polos se dejan como marcadores: se recolocan al final, en el
    // centro del anillo que cierran. Proyectar la dirección (0,±1,0) puede
    // caer en cualquier punto del modelo (p. ej. en un anillo) y generar
    // abanicos gigantes que atraviesan la figura.
    let north_idx = verts.len() as u32;
    verts.push((Vec3::Y, Vec3::Y));
    let south_idx = verts.len() as u32;
    verts.push((-Vec3::Y, -Vec3::Y));
    let mut ring_start: Vec<usize> = Vec::with_capacity(lat_rings);
    for i in 0..lat_rings {
        let lat = lat0 + (lat_n - lat0) * (i as f32 / (lat_rings - 1) as f32);
        let start = verts.len();
        for j in 0..lon_segs {
            let phi = 360.0 * j as f32 / lon_segs as f32;
            verts.push(snap(normalize(lat, phi)));
        }
        ring_start.push(start);
    }
    // Colocar cada polo en el centro de su anillo, pegado a la superficie.
    let close_ring = |verts: &mut Vec<(Vec3, Vec3)>, ring: usize, pole: usize| {
        let start = ring_start[ring];
        let mut acc = Vec3::ZERO;
        for j in 0..lon_segs {
            acc += verts[start + j].0;
        }
        let avg = acc / lon_segs as f32;
        let (pos, normal) = match high.closest_point(avg) {
            Some(hit) => (hit.pos + hit.normal * RETOPO_LIFT, hit.normal),
            None => verts[start].clone(),
        };
        verts[pole] = (pos, normal);
    };
    close_ring(&mut verts, lat_rings - 1, north_idx as usize);
    close_ring(&mut verts, 0, south_idx as usize);
    let mut faces: Vec<[u32; 4]> = Vec::with_capacity((lat_rings - 1) * lon_segs + 2 * lon_segs);
    // El anillo 0 está en lat0 (-80°, sur) y el último en latN (+80°, norte):
    // cada casquete debe usar el anillo que tiene al lado, no el opuesto.
    let ring_north = ring_start[lat_rings - 1];
    for j in 0..lon_segs {
        let j1 = (j + 1) % lon_segs;
        faces.push([north_idx, (ring_north + j1) as u32, (ring_north + j) as u32, (ring_north + j) as u32]);
    }
    for i in 0..lat_rings - 1 {
        let a = ring_start[i];
        let b = ring_start[i + 1];
        for j in 0..lon_segs {
            let j1 = (j + 1) % lon_segs;
            // Sentido antihorario visto desde fuera (normales hacia afuera).
            faces.push([(a + j) as u32, (b + j) as u32, (b + j1) as u32, (a + j1) as u32]);
        }
    }
    let ring_south = ring_start[0];
    for j in 0..lon_segs {
        let j1 = (j + 1) % lon_segs;
        faces.push([south_idx, (ring_south + j) as u32, (ring_south + j1) as u32, (ring_south + j1) as u32]);
    }
    // Relajación sobre la superficie: reparte mejor los vértices (Laplaciano)
    // y los vuelve a proyectar, así los quads salen más cuadrados y no
    // quedan filas apelotonadas o estiradas.
    {
        let mut adjacency: Vec<Vec<u32>> = vec![Vec::new(); verts.len()];
        for f in &faces {
            let n = if f[2] == f[3] { 3 } else { 4 };
            for k in 0..n {
                let a = f[k] as usize;
                let b = f[(k + 1) % n] as usize;
                adjacency[a].push(b as u32);
                adjacency[b].push(a as u32);
            }
        }
        let mean_edge = {
            let mut sum = 0.0f32;
            let mut count = 0usize;
            for (i, ns) in adjacency.iter().enumerate() {
                for &n in ns {
                    if (n as usize) > i {
                        sum += (verts[i].0 - verts[n as usize].0).length();
                        count += 1;
                    }
                }
            }
            if count == 0 { 0.0 } else { sum / count as f32 }
        };
        let max_step = (mean_edge * 0.5).max(1e-4);
        let (mean0, worst0, folded0) = auto_mesh_quality(&verts, &faces, high);
        let snapshot = verts.clone();
        for _ in 0..3 {
            for i in 2..verts.len() {
                if adjacency[i].is_empty() {
                    continue;
                }
                let mut avg = Vec3::ZERO;
                for &n in &adjacency[i] {
                    avg += verts[n as usize].0;
                }
                avg /= adjacency[i].len() as f32;
                let mut target = verts[i].0.lerp(avg, 0.35);
                let delta = target - verts[i].0;
                if delta.length() > max_step {
                    target = verts[i].0 + delta.normalize() * max_step;
                }
                if let Some(hit) = high.closest_point(target) {
                    verts[i].0 = hit.pos + hit.normal * RETOPO_LIFT;
                    verts[i].1 = hit.normal;
                }
            }
        }
        // En formas con agujeros el relajado puede plegar la malla: si empeora
        // la calidad, se descarta y se queda el resultado directo.
        let (mean1, worst1, folded1) = auto_mesh_quality(&verts, &faces, high);
        let better = folded1 <= folded0
            && worst1 <= (worst0 * 1.25).max(6.0)
            && mean1 < mean0;
        if !better {
            verts = snapshot;
        }
    }
    // Orientar cada cara hacia fuera comparando con la normal real del modelo.
    // En modelos que no son esferas (anillos, tubos) el abanico de los polos
    // puede quedar del revés; así se corrige caso por caso.
    for f in faces.iter_mut() {
        let tri = f[2] == f[3];
        let p = |i: u32| verts[i as usize].0;
        let (a, b, c, d) = (p(f[0]), p(f[1]), p(f[2]), p(f[3]));
        let n = (b - a).cross(c - a) + (c - a).cross(d - a);
        let centroid = (a + b + c + d) * 0.25;
        if let Some(hit) = high.closest_point(centroid) {
            if n.dot(hit.normal) < 0.0 {
                if tri {
                    f.swap(1, 2);
                } else {
                    f.swap(1, 3);
                }
            }
        }
    }
    let mut out = AutoRetopo { verts, faces };
    finish_auto(&mut out, high, mirror_axis, center, tol);
    Ok(out)
}

/// Base perpendicular a un eje principal.
fn axis_frame(axis: usize) -> (Vec3, Vec3) {
    match axis {
        0 => (Vec3::Y, Vec3::Z),
        1 => (Vec3::X, Vec3::Z),
        _ => (Vec3::X, Vec3::Y),
    }
}

fn axis_dir(axis: usize) -> Vec3 {
    match axis {
        0 => Vec3::X,
        1 => Vec3::Y,
        _ => Vec3::Z,
    }
}

/// Detecta piezas con forma de anillo (toro, arandela): un agujero que
/// atraviesa la caja envolvente y un tubo de seccion compacta. Devuelve el eje
/// del agujero, el centro, el radio mayor, el radio del tubo y su media altura.
fn detect_ring(high: &TriMesh) -> Option<(usize, Vec3, f32, f32, f32)> {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for p in &high.positions {
        min = min.min(*p);
        max = max.max(*p);
    }
    if !min.is_finite() {
        return None;
    }
    let center = (min + max) * 0.5;
    let extent = (max - min).max_element().max(1e-6);
    let probe = extent * 2.0;
    let size = (max - min).to_array();
    for axis in 0..3 {
        let a = axis_dir(axis);
        let (e1, e2) = axis_frame(axis);
        // El agujero tiene que estar libre en los dos sentidos del eje.
        if high.raycast(center, a).is_some() || high.raycast(center, -a).is_some() {
            continue;
        }
        let mut inner_sum = 0.0f32;
        let mut outer_sum = 0.0f32;
        let mut n = 0usize;
        let mut ok = true;
        for k in 0..16 {
            let t = std::f32::consts::TAU * k as f32 / 16.0;
            let u = e1 * t.cos() + e2 * t.sin();
            let Some(h_in) = high.raycast(center, u) else {
                ok = false;
                break;
            };
            let Some(h_out) = high.raycast(center + u * probe, -u) else {
                ok = false;
                break;
            };
            let r_in = (h_in.pos - center).length();
            let r_out = (h_out.pos - center).length();
            if r_out <= r_in + extent * 0.01 {
                ok = false;
                break;
            }
            inner_sum += r_in;
            outer_sum += r_out;
            n += 1;
        }
        if !ok || n < 12 {
            continue;
        }
        let r_in = inner_sum / n as f32;
        let r_out = outer_sum / n as f32;
        let tube = (r_out - r_in) * 0.5;
        let ring_r = (r_out + r_in) * 0.5;
        let half_h = size[axis] * 0.5;
        if r_in < extent * 0.04 || tube < extent * 0.02 {
            continue;
        }
        // Seccion del tubo compacta: descarta tubos largos (caños, vasos).
        let ratio = half_h / tube;
        if !(0.35..=2.5).contains(&ratio) {
            continue;
        }
        return Some((axis, center, ring_r, tube, half_h));
    }
    None
}

/// Rejilla de toro ajustada a la superficie: `around` divisiones alrededor del
/// anillo y `tube_segs` alrededor del tubo. No hay polos, asi que el interior
/// del agujero queda con quads del mismo tamano que el exterior.
fn auto_remesh_ring(
    high: &TriMesh,
    axis: usize,
    center: Vec3,
    ring_r: f32,
    tube_r: f32,
    half_h: f32,
    around: usize,
    tube_segs: usize,
) -> AutoRetopo {
    let a = axis_dir(axis);
    let (e1, e2) = axis_frame(axis);
    let probe = ring_r + tube_r * 4.0 + 0.5;
    let mut verts: Vec<(Vec3, Vec3)> = Vec::with_capacity(around * tube_segs);
    for i in 0..around {
        let t = std::f32::consts::TAU * i as f32 / around as f32;
        let u = e1 * t.cos() + e2 * t.sin();
        // Radios reales en esta direccion: soporta anillos ovalados.
        let r_in = high
            .raycast(center, u)
            .map(|h| (h.pos - center).length())
            .unwrap_or(ring_r - tube_r);
        let r_out = high
            .raycast(center + u * probe, -u)
            .map(|h| (h.pos - center).length())
            .unwrap_or(ring_r + tube_r);
        let (rr, tr) = if r_out > r_in + 1e-3 {
            ((r_in + r_out) * 0.5, (r_out - r_in) * 0.5)
        } else {
            (ring_r, tube_r)
        };
        let ring_center = center + u * rr;
        for j in 0..tube_segs {
            let phi = std::f32::consts::TAU * j as f32 / tube_segs as f32;
            // Punto ideal de la seccion (elipse si el tubo no es redondo).
            let ideal = ring_center + u * (tr * phi.cos()) + a * (half_h * phi.sin());
            let local = ideal - ring_center;
            let dir = local.normalize_or_zero();
            let start = ring_center + dir * (local.length().max(1e-3) * 3.0 + 0.2);
            let (pos, normal) = match high.raycast(start, -dir) {
                Some(h) => (h.pos + h.normal * RETOPO_LIFT, h.normal),
                None => match high.closest_point(ideal) {
                    Some(h) => (h.pos + h.normal * RETOPO_LIFT, h.normal),
                    None => (ideal, dir),
                },
            };
            verts.push((pos, normal));
        }
    }
    let mut faces: Vec<[u32; 4]> = Vec::with_capacity(around * tube_segs);
    for i in 0..around {
        let i1 = (i + 1) % around;
        for j in 0..tube_segs {
            let j1 = (j + 1) % tube_segs;
            faces.push([
                (i * tube_segs + j) as u32,
                (i1 * tube_segs + j) as u32,
                (i1 * tube_segs + j1) as u32,
                (i * tube_segs + j1) as u32,
            ]);
        }
    }
    // Orientar cada cara con la normal real de la superficie.
    for f in faces.iter_mut() {
        let p = |i: u32| verts[i as usize].0;
        let (q0, q1, q2, q3) = (p(f[0]), p(f[1]), p(f[2]), p(f[3]));
        let n = (q1 - q0).cross(q2 - q0) + (q2 - q0).cross(q3 - q0);
        let centroid = (q0 + q1 + q2 + q3) * 0.25;
        if let Some(hit) = high.closest_point(centroid) {
            if n.dot(hit.normal) < 0.0 {
                f.swap(1, 3);
            }
        }
    }
    AutoRetopo { verts, faces }
}

/// Distance (in normalized world units) that retopology points float above the
/// high density surface so they never z-fight with it.
pub const RETOPO_LIFT: f32 = 0.007;
pub const NORMALIZED_SIZE: f32 = 2.0;

#[derive(Clone, Copy, Debug)]
pub struct SurfaceHit {
    pub pos: Vec3,
    pub normal: Vec3,
    pub dist: f32,
}

// ---------------------------------------------------------------------------
// BVH
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct BvhNode {
    min: Vec3,
    max: Vec3,
    left: i32,
    right: i32,
    start: u32,
    count: u32,
}

impl BvhNode {
    fn leaf() -> Self {
        Self {
            min: Vec3::splat(f32::INFINITY),
            max: Vec3::splat(f32::NEG_INFINITY),
            left: -1,
            right: -1,
            start: 0,
            count: 0,
        }
    }
}

#[derive(Clone, Default)]
struct Bvh {
    nodes: Vec<BvhNode>,
    order: Vec<u32>,
}

impl Bvh {
    fn build(positions: &[Vec3], tris: &[[u32; 3]]) -> Self {
        let mut order: Vec<u32> = (0..tris.len() as u32).collect();
        let mut bvh = Bvh {
            nodes: Vec::new(),
            order: Vec::new(),
        };
        if !tris.is_empty() {
            bvh.build_node(&mut order, positions, tris, 0);
            bvh.order = order;
        }
        bvh
    }

    fn build_node(&mut self, order: &mut [u32], positions: &[Vec3], tris: &[[u32; 3]], depth: u32) -> i32 {
        let idx = self.nodes.len() as i32;
        self.nodes.push(BvhNode::leaf());
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for &ti in order.iter() {
            let t = tris[ti as usize];
            for k in 0..3 {
                let p = positions[t[k] as usize];
                min = min.min(p);
                max = max.max(p);
            }
        }
        let count = order.len();
        self.nodes[idx as usize].min = min;
        self.nodes[idx as usize].max = max;

        if count <= 8 || depth > 40 {
            self.nodes[idx as usize].start = 0; // filled by caller via final order lookup
            self.nodes[idx as usize].count = count as u32;
            return idx;
        }

        let extent = max - min;
        let axis = if extent.x >= extent.y && extent.x >= extent.z {
            0
        } else if extent.y >= extent.z {
            1
        } else {
            2
        };
        let center = |ti: u32| -> f32 {
            let t = tris[ti as usize];
            let a = positions[t[0] as usize][axis];
            let b = positions[t[1] as usize][axis];
            let c = positions[t[2] as usize][axis];
            (a + b + c) / 3.0
        };
        let mid = count / 2;
        order.select_nth_unstable_by(mid, |a, b| {
            center(*a)
                .partial_cmp(&center(*b))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let (lo, hi) = order.split_at_mut(mid);
        let left = self.build_node(lo, positions, tris, depth + 1);
        let right = self.build_node(hi, positions, tris, depth + 1);
        self.nodes[idx as usize].left = left;
        self.nodes[idx as usize].right = right;
        idx
    }

    /// Leaves refer to ranges in `self.order`; after building, translate the
    /// implicit slice positions into order ranges.
    fn fix_ranges(&mut self) {
        fn walk(bvh: &mut Bvh, idx: usize, cursor: &mut u32) {
            let is_leaf = bvh.nodes[idx].left < 0;
            if is_leaf {
                let count = bvh.nodes[idx].count;
                bvh.nodes[idx].start = *cursor;
                *cursor += count;
            } else {
                let l = bvh.nodes[idx].left as usize;
                let r = bvh.nodes[idx].right as usize;
                walk(bvh, l, cursor);
                walk(bvh, r, cursor);
            }
        }
        if !self.nodes.is_empty() {
            let mut cursor = 0;
            walk(self, 0, &mut cursor);
        }
    }
}

// ---------------------------------------------------------------------------
// TriMesh
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct TriMesh {
    pub name: String,
    pub display_name: String,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub tris: Vec<[u32; 3]>,
    pub source_path: Option<PathBuf>,
    pub auto_rotated: bool,
    bvh: Bvh,
}

impl TriMesh {
    pub fn from_parts(name: impl Into<String>, mut positions: Vec<Vec3>, mut tris: Vec<[u32; 3]>) -> Result<Self, String> {
        if positions.is_empty() || tris.is_empty() {
            return Err("La malla no tiene caras".to_string());
        }
        // Discard degenerate faces and out-of-range indices.
        tris.retain(|t| {
            let max = t[0].max(t[1]).max(t[2]) as usize;
            max < positions.len() && t[0] != t[1] && t[1] != t[2] && t[0] != t[2]
        });
        if tris.is_empty() {
            return Err("La malla no tiene triángulos válidos".to_string());
        }
        let name = name.into();
        positions = normalize_positions(positions, &tris);
        let normals = compute_normals(&positions, &tris);
        let bvh = Bvh::build(&positions, &tris);
        let mut bvh = bvh;
        bvh.fix_ranges();
        let display_name = prettify(&name);
        Ok(Self {
            name,
            display_name,
            positions,
            normals,
            tris,
            source_path: None,
            auto_rotated: false,
            bvh,
        })
    }

    pub fn tri_count(&self) -> usize {
        self.tris.len()
    }

    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    pub fn raycast(&self, origin: Vec3, dir: Vec3) -> Option<SurfaceHit> {
        if self.bvh.nodes.is_empty() {
            return None;
        }
        let inv = vec3(
            1.0 / safe_dir(dir.x),
            1.0 / safe_dir(dir.y),
            1.0 / safe_dir(dir.z),
        );
        let mut best = f32::INFINITY;
        let mut best_tri = usize::MAX;
        let mut best_uv = (0.0f32, 0.0f32);
        // Pila fija: el BVH limita la profundidad, así las consultas no
        // reservan memoria en cada fotograma.
        let mut stack = [0u32; 96];
        let mut top = 0usize;
        stack[top] = 0;
        top += 1;
        while top > 0 {
            top -= 1;
            let ni = stack[top];
            let node = self.bvh.nodes[ni as usize];
            if !ray_aabb(origin, inv, node.min, node.max, best) {
                continue;
            }
            if node.left < 0 {
                for k in 0..node.count {
                    let ti = self.bvh.order[(node.start + k) as usize] as usize;
                    if let Some((t, u, v)) = ray_tri(origin, dir, self.tri_pos(ti)) {
                        if t > 0.0 && t < best {
                            best = t;
                            best_tri = ti;
                            best_uv = (u, v);
                        }
                    }
                }
            } else {
                stack[top] = node.left as u32;
                top += 1;
                stack[top] = node.right as u32;
                top += 1;
            }
        }
        if best_tri == usize::MAX {
            return None;
        }
        let t = self.tris[best_tri];
        let w = 1.0 - best_uv.0 - best_uv.1;
        let n = (self.normals[t[0] as usize] * w
            + self.normals[t[1] as usize] * best_uv.0
            + self.normals[t[2] as usize] * best_uv.1)
            .normalize_or_zero();
        Some(SurfaceHit {
            pos: origin + dir * best,
            normal: if n.length_squared() > 0.0 { n } else { self.tri_normal(best_tri) },
            dist: best,
        })
    }

    pub fn closest_point(&self, p: Vec3) -> Option<SurfaceHit> {
        if self.bvh.nodes.is_empty() {
            return None;
        }
        let mut best_d2 = f32::INFINITY;
        let mut best_pos = Vec3::ZERO;
        let mut best_tri = usize::MAX;
        let mut stack = [0u32; 96];
        let mut top = 0usize;
        stack[top] = 0;
        top += 1;
        while top > 0 {
            top -= 1;
            let ni = stack[top];
            let node = self.bvh.nodes[ni as usize];
            if dist2_to_aabb(p, node.min, node.max) > best_d2 {
                continue;
            }
            if node.left < 0 {
                for k in 0..node.count {
                    let ti = self.bvh.order[(node.start + k) as usize] as usize;
                    let cp = closest_on_tri(p, self.tri_pos(ti));
                    let d2 = (cp - p).length_squared();
                    if d2 < best_d2 {
                        best_d2 = d2;
                        best_pos = cp;
                        best_tri = ti;
                    }
                }
            } else {
                // Visitar primero el hijo más cercano y descartar el otro en
                // cuanto su caja quede fuera del mejor punto encontrado: en
                // mallas de millones de triángulos esto recorta mucho el
                // recorrido de cada consulta.
                let l = node.left as usize;
                let r = node.right as usize;
                let dl = dist2_to_aabb(p, self.bvh.nodes[l].min, self.bvh.nodes[l].max);
                let dr = dist2_to_aabb(p, self.bvh.nodes[r].min, self.bvh.nodes[r].max);
                if dl <= dr {
                    if dr <= best_d2 {
                        stack[top] = r as u32;
                        top += 1;
                    }
                    if dl <= best_d2 {
                        stack[top] = l as u32;
                        top += 1;
                    }
                } else {
                    if dl <= best_d2 {
                        stack[top] = l as u32;
                        top += 1;
                    }
                    if dr <= best_d2 {
                        stack[top] = r as u32;
                        top += 1;
                    }
                }
            }
        }
        if best_tri == usize::MAX {
            return None;
        }
        Some(SurfaceHit {
            pos: best_pos,
            normal: self.tri_normal(best_tri),
            dist: best_d2.sqrt(),
        })
    }

    pub fn tri_pos(&self, i: usize) -> [Vec3; 3] {
        let t = self.tris[i];
        [
            self.positions[t[0] as usize],
            self.positions[t[1] as usize],
            self.positions[t[2] as usize],
        ]
    }

    pub fn tri_normal(&self, i: usize) -> Vec3 {
        let p = self.tri_pos(i);
        (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero()
    }

    pub fn build_render_meshes(&self, camera: Vec3) -> Vec<Mesh> {
        // Se comparte un vértice por posición en lugar de duplicarlo en cada
        // triángulo, y cada drawcall aprovecha el índice u16 casi entero. Un
        // modelo de millones de triángulos pasa de miles de drawcalls a unas
        // decenas, sin copiar la malla entera a la GPU.
        const VERT_BUDGET: usize = 64_000;
        const INDEX_BUDGET: usize = 230_000;

        let mut meshes = Vec::new();
        let mut vertices: Vec<Vertex> = Vec::with_capacity(VERT_BUDGET.min(8192));
        let mut indices: Vec<u16> = Vec::with_capacity(INDEX_BUDGET.min(self.tris.len() * 3));
        let mut local: Vec<u32> = vec![u32::MAX; self.positions.len()];
        let mut used: Vec<u32> = Vec::with_capacity(VERT_BUDGET);
        let flush = |vertices: &mut Vec<Vertex>,
                     indices: &mut Vec<u16>,
                     used: &mut Vec<u32>,
                     local: &mut [u32],
                     meshes: &mut Vec<Mesh>| {
            if indices.is_empty() {
                return;
            }
            meshes.push(Mesh {
                vertices: std::mem::take(vertices),
                indices: std::mem::take(indices),
                texture: None,
            });
            for &vi in used.iter() {
                local[vi as usize] = u32::MAX;
            }
            used.clear();
        };

        for ti in 0..self.tris.len() {
            let tri = self.tris[ti];
            let mut new_verts = 0usize;
            for &vi in &tri {
                if local[vi as usize] == u32::MAX {
                    new_verts += 1;
                }
            }
            // Reserva hueco para este triángulo; si no cabe, se cierra el
            // drawcall actual y se empieza otro con índices locales nuevos.
            if indices.len() + 3 > INDEX_BUDGET || vertices.len() + new_verts > VERT_BUDGET {
                flush(&mut vertices, &mut indices, &mut used, &mut local, &mut meshes);
            }
            for &vi in &tri {
                let vi = vi as usize;
                let li = local[vi];
                let li = if li == u32::MAX {
                    let li = vertices.len() as u16;
                    local[vi] = li as u32;
                    used.push(vi as u32);
                    let n = self.normals[vi];
                    let pos = self.positions[vi];
                    vertices.push(Vertex {
                        position: pos,
                        uv: vec2(0.0, 0.0),
                        color: clay_color(n, pos, camera).into(),
                        normal: vec4(n.x, n.y, n.z, 1.0),
                    });
                    li
                } else {
                    li as u16
                };
                indices.push(li);
            }
        }
        flush(&mut vertices, &mut indices, &mut used, &mut local, &mut meshes);
        meshes
    }

    pub fn write_obj(&self, path: &Path) -> Result<(), String> {
        let mut s = String::new();
        s.push_str("# rept 1 - malla de ejemplo generada por la aplicacion\n");
        s.push_str(&format!("o {}\n", obj_token(&self.name)));
        for p in &self.positions {
            s.push_str(&format!("v {:.6} {:.6} {:.6}\n", p.x, p.y, p.z));
        }
        for n in &self.normals {
            s.push_str(&format!("vn {:.6} {:.6} {:.6}\n", n.x, n.y, n.z));
        }
        for t in &self.tris {
            s.push_str(&format!(
                "f {0}//{0} {1}//{1} {2}//{2}\n",
                t[0] + 1,
                t[1] + 1,
                t[2] + 1
            ));
        }
        fs::write(path, s).map_err(|e| format!("No se pudo escribir {}: {e}", path.display()))
    }

    pub fn write_ply_ascii(&self, path: &Path) -> Result<(), String> {
        let mut s = String::new();
        s.push_str("ply\nformat ascii 1.0\n");
        s.push_str("comment rept 1 - malla de ejemplo generada por la aplicacion\n");
        s.push_str(&format!("element vertex {}\n", self.positions.len()));
        s.push_str("property float x\nproperty float y\nproperty float z\n");
        s.push_str("property float nx\nproperty float ny\nproperty float nz\n");
        s.push_str(&format!("element face {}\n", self.tris.len()));
        s.push_str("property list uchar int vertex_indices\nend_header\n");
        for (i, p) in self.positions.iter().enumerate() {
            let n = self.normals[i];
            s.push_str(&format!(
                "{:.6} {:.6} {:.6} {:.6} {:.6} {:.6}\n",
                p.x, p.y, p.z, n.x, n.y, n.z
            ));
        }
        for t in &self.tris {
            s.push_str(&format!("3 {} {} {}\n", t[0], t[1], t[2]));
        }
        fs::write(path, s).map_err(|e| format!("No se pudo escribir {}: {e}", path.display()))
    }
}

/// Remuestrea una polilínea para que los puntos queden a una distancia
/// aproximadamente constante. El último punto original siempre se conserva.
fn resample_polyline(points: &[Vec3], step: f32) -> Vec<Vec3> {
    let step = step.max(1e-3);
    if points.len() < 2 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(points.len());
    out.push(points[0]);
    let mut prev = points[0];
    let mut carried = 0.0f32;
    for &p in &points[1..] {
        let seg = p - prev;
        let d = seg.length();
        if d < 1e-6 {
            prev = p;
            continue;
        }
        let mut s = step - carried;
        while s <= d {
            out.push(prev + seg * (s / d));
            s += step;
        }
        carried = d - (s - step);
        prev = p;
    }
    if let Some(&last) = points.last()
        && out
            .last()
            .map(|p| p.distance(last) > step * 0.3)
            .unwrap_or(true)
    {
        out.push(last);
    }
    out
}

/// Suavizado 1-2-1 de los puntos interiores, para quitar el temblor del ratón.
fn smooth_polyline(points: &mut [Vec3]) {
    if points.len() < 3 {
        return;
    }
    let src = points.to_vec();
    for i in 1..points.len() - 1 {
        points[i] = src[i - 1] * 0.25 + src[i] * 0.5 + src[i + 1] * 0.25;
    }
}

/// Convierte un trazo de lápiz en una cinta de quads pegada a la superficie.
///
/// - Se remuestrea el trazo con separación ~ancho, así los quads salen casi
///   cuadrados y el trazado marca la dirección de la malla.
/// - Cada estación se parte en dos vértices (izquierda/derecha) sobre el plano
///   tangente y ambos se pegan a la superficie con `closest_point`.
/// - El ancho es constante: los laterales quedan rectos. Donde los dos lados
///   caen en el mismo punto (cresta o pliegue) la estación se cierra y la cinta
///   sigue como triángulo, sin dejar huecos ni vértices sueltos.
pub fn trace_ribbon(
    high: &TriMesh,
    stroke: &[Vec3],
    width: f32,
) -> (Vec<(Vec3, Vec3)>, Vec<[u32; 4]>) {
    let width = width.clamp(0.015, 0.5);
    let total: f32 = stroke.windows(2).map(|w| w[0].distance(w[1])).sum();
    if total < width * 0.5 {
        return (Vec::new(), Vec::new());
    }
    // Nunca más de 600 estaciones: mantiene el trazado fluido.
    let step = (width * 0.9).max(total / 600.0).max(0.01);
    let mut points = resample_polyline(stroke, step);
    smooth_polyline(&mut points);
    points = resample_polyline(&points, step);
    if points.len() < 2 {
        return (Vec::new(), Vec::new());
    }

    let n = points.len();
    let mut normals = Vec::with_capacity(n);
    let mut tangents = Vec::with_capacity(n);
    for i in 0..n {
        let p = points[i];
        let normal = high
            .closest_point(p)
            .map(|h| h.normal)
            .unwrap_or(Vec3::Y)
            .normalize_or_zero();
        let normal = if normal.length_squared() < 1e-8 { Vec3::Y } else { normal };
        let raw = if i == 0 {
            points[1] - points[0]
        } else if i + 1 == n {
            points[i] - points[i - 1]
        } else {
            points[i + 1] - points[i - 1]
        };
        let mut t = raw - normal * raw.dot(normal);
        if t.length_squared() < 1e-8 {
            t = normal.cross(Vec3::Y);
        }
        if t.length_squared() < 1e-8 {
            t = normal.cross(Vec3::X);
        }
        tangents.push(t.normalize_or_zero());
        normals.push(normal);
    }

    // Ancho constante: la cinta mantiene los laterales rectos y los quads
    // regulares. Si un giro muy cerrado la monta sobre sí misma, es preferible
    // a que los lados cambien de grosor.

    let mut verts: Vec<(Vec3, Vec3)> = Vec::with_capacity(n * 2);
    let mut left: Vec<u32> = Vec::with_capacity(n);
    let mut right: Vec<u32> = Vec::with_capacity(n);
    for i in 0..n {
        let normal = normals[i];
        let mut side = normal.cross(tangents[i]);
        if side.length_squared() < 1e-8 {
            side = normal.cross(Vec3::X);
        }
        let side = side.normalize_or_zero();
        let half = width * 0.5;
        let p = points[i];
        let project = |q: Vec3| -> (Vec3, Vec3) {
            match high.closest_point(q) {
                Some(h) => {
                    let hn = h.normal.normalize_or_zero();
                    (h.pos + hn * RETOPO_LIFT, h.normal)
                }
                None => (q + normal * RETOPO_LIFT, normal),
            }
        };
        let pa = project(p + side * half);
        let pb = project(p - side * half);
        let a = verts.len() as u32;
        verts.push(pa);
        let b = verts.len() as u32;
        verts.push(pb);
        // Si los dos lados caen en el mismo punto de la superficie (cresta,
        // pliegue o borde), la estacion se cierra en un solo vertice: la cinta
        // pasa a triangulo en vez de dejar la celda vacia con puntos sueltos.
        let (li, ri) = if pa.0.distance_squared(pb.0) < 1e-10 {
            verts.pop();
            (a, a)
        } else {
            (a, b)
        };
        left.push(li);
        right.push(ri);
    }

    let mut faces = Vec::with_capacity(n - 1);
    for i in 0..n - 1 {
        let (l0, r0, r1, l1) = (
            left[i] as usize,
            right[i] as usize,
            right[i + 1] as usize,
            left[i + 1] as usize,
        );
        // Los dos extremos cerrados: la celda no aporta superficie.
        if l0 == r0 && l1 == r1 {
            continue;
        }
        let a = verts[l0].0;
        let b = verts[r0].0;
        let c = verts[r1].0;
        let d = verts[l1].0;
        // Descarta quads degenerados (zonas donde la cinta se cierra).
        let area = (b - a).cross(c - a).length() + (c - a).cross(d - a).length();
        if area <= 1e-8 {
            continue;
        }
        // Orientación garantizada: la cara mira hacia el exterior usando las
        // normales de la superficie, aunque la cinta cruce una zona concava.
        let avg_n = (verts[l0].1 + verts[r0].1 + verts[r1].1 + verts[l1].1).normalize_or_zero();
        let face_n = (b - a).cross(c - a) + (c - a).cross(d - a);
        let face = if face_n.dot(avg_n) < 0.0 {
            [l0 as u32, l1 as u32, r1 as u32, r0 as u32]
        } else {
            [l0 as u32, r0 as u32, r1 as u32, l1 as u32]
        };
        faces.push(face);
    }
    // Nunca devolver vertices que ninguna cara usa: se verian como puntos
    // sueltos y el usuario creeria que el trazado no creo la malla.
    let mut used = vec![false; verts.len()];
    for f in &faces {
        for &i in f {
            used[i as usize] = true;
        }
    }
    if used.iter().any(|u| !u) {
        let mut remap = vec![0u32; verts.len()];
        let mut kept: Vec<(Vec3, Vec3)> = Vec::with_capacity(verts.len());
        for (i, v) in verts.into_iter().enumerate() {
            if used[i] {
                remap[i] = kept.len() as u32;
                kept.push(v);
            }
        }
        for f in faces.iter_mut() {
            for i in f.iter_mut() {
                *i = remap[*i as usize];
            }
        }
        verts = kept;
    }
    (verts, faces)
}

fn obj_token(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect()
}

fn prettify(name: &str) -> String {
    let base = Path::new(name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| name.to_string());
    let mut out = String::new();
    for (i, w) in base.split(['_', '-', ' ']).filter(|w| !w.is_empty()).enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let mut chars = w.chars();
        if let Some(c) = chars.next() {
            out.extend(c.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    if out.is_empty() {
        "Modelo".to_string()
    } else {
        out
    }
}

fn safe_dir(v: f32) -> f32 {
    if v.abs() < 1e-8 {
        1e-8 * if v < 0.0 { -1.0 } else { 1.0 }
    } else {
        v
    }
}

fn ray_aabb(origin: Vec3, inv: Vec3, min: Vec3, max: Vec3, max_t: f32) -> bool {
    let t1 = (min - origin) * inv;
    let t2 = (max - origin) * inv;
    let tmin_v = t1.min(t2);
    let tmax_v = t1.max(t2);
    let tmin = tmin_v.max_element().max(0.0);
    let tmax = tmax_v.min_element().min(max_t);
    tmin <= tmax
}

fn dist2_to_aabb(p: Vec3, min: Vec3, max: Vec3) -> f32 {
    let q = p.max(min).min(max);
    (q - p).length_squared()
}

fn ray_tri(ro: Vec3, rd: Vec3, tri: [Vec3; 3]) -> Option<(f32, f32, f32)> {
    let e1 = tri[1] - tri[0];
    let e2 = tri[2] - tri[0];
    let pv = rd.cross(e2);
    let det = e1.dot(pv);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    let tv = ro - tri[0];
    let u = tv.dot(pv) * inv;
    if !(-1e-5..=1.00001).contains(&u) {
        return None;
    }
    let qv = tv.cross(e1);
    let v = rd.dot(qv) * inv;
    if v < -1e-5 || u + v > 1.00001 {
        return None;
    }
    let t = e2.dot(qv) * inv;
    Some((t, u, v))
}

fn closest_on_tri(p: Vec3, tri: [Vec3; 3]) -> Vec3 {
    let a = tri[0];
    let b = tri[1];
    let c = tri[2];
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a + ab * v;
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a + ac * w;
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b + (c - b) * w;
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}

fn normalize_positions(mut positions: Vec<Vec3>, tris: &[[u32; 3]]) -> Vec<Vec3> {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for p in &positions {
        min = min.min(*p);
        max = max.max(*p);
    }
    let center = (min + max) * 0.5;
    let extent = max - min;
    let biggest = extent.max_element().max(1e-6);
    let scale = NORMALIZED_SIZE / biggest;
    for p in positions.iter_mut() {
        *p = (*p - center) * scale;
    }
    let _ = tris;
    positions
}

/// Rotate Z-up content to Y-up when the model is clearly taller on Z.
fn auto_axis_fix(positions: &mut [Vec3]) -> bool {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for p in positions.iter() {
        min = min.min(*p);
        max = max.max(*p);
    }
    let e = max - min;
    if e.z > e.y * 1.35 && e.z > e.x * 1.05 {
        let rot = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
        for p in positions.iter_mut() {
            *p = rot * *p;
        }
        true
    } else {
        false
    }
}

fn compute_normals(positions: &[Vec3], tris: &[[u32; 3]]) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for t in tris {
        let a = positions[t[0] as usize];
        let b = positions[t[1] as usize];
        let c = positions[t[2] as usize];
        let n = (b - a).cross(c - a);
        normals[t[0] as usize] += n;
        normals[t[1] as usize] += n;
        normals[t[2] as usize] += n;
    }
    for n in normals.iter_mut() {
        *n = n.normalize_or_zero();
        if n.length_squared() < 1e-8 {
            *n = Vec3::Y;
        }
    }
    normals
}

fn signed_volume(positions: &[Vec3], tris: &[[u32; 3]]) -> f32 {
    let mut v = 0.0;
    for t in tris {
        let a = positions[t[0] as usize];
        let b = positions[t[1] as usize];
        let c = positions[t[2] as usize];
        v += a.dot(b.cross(c)) / 6.0;
    }
    v
}

fn clay_color(n: Vec3, pos: Vec3, camera: Vec3) -> Color {
    let l_key = vec3(-0.42, 0.86, 0.52).normalize();
    let l_fill = vec3(0.62, 0.18, 0.44).normalize();
    let v = (camera - pos).normalize_or_zero();
    let key = n.dot(l_key).max(0.0);
    let fill = n.dot(l_fill).max(0.0);
    let half = (l_key + v).normalize_or_zero();
    let spec = n.dot(half).max(0.0).powf(38.0);
    let rim = (1.0 - n.dot(v).max(0.0)).powf(3.0);
    let base = vec3(0.63, 0.605, 0.565);
    let mut c = base * (0.24 + 0.80 * key)
        + vec3(0.07, 0.10, 0.13) * fill * 0.55
        + vec3(0.85, 0.92, 1.0) * spec * 0.22
        + vec3(0.10, 0.18, 0.22) * rim * 0.42;
    c = c.clamp(Vec3::ZERO, Vec3::ONE);
    // A whisper of warm/cool variation keeps the clay from looking flat.
    c.x += 0.012 * (pos.y * 2.3).sin();
    c.z += 0.010 * (pos.x * 2.7).cos();
    Color::new(c.x, c.y, c.z, 1.0)
}

// ---------------------------------------------------------------------------
// Loading
// ---------------------------------------------------------------------------

pub fn load_file(path: &Path) -> Result<TriMesh, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let (positions, tris, explicit_name) = match ext.as_str() {
        "obj" => parse_obj(path)?,
        "ply" => parse_ply(path)?,
        "fbx" => parse_fbx(path)?,
        "stl" => parse_stl(path)?,
        "off" => parse_off(path)?,
        "glb" => parse_glb(path)?,
        _ => return Err("Solo se admiten archivos .obj, .ply, .fbx, .stl, .off y .glb".to_string()),
    };
    if positions.len() > 8_000_000 || tris.len() > 6_000_000 {
        return Err(
            "La malla es demasiado grande para esta versión (máx. ~6.000.000 triángulos y 8.000.000 vértices)"
                .to_string(),
        );
    }
    let name = explicit_name.unwrap_or_else(|| {
        path.file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "Modelo".to_string())
    });
    let mut positions = positions;
    let auto_rotated = auto_axis_fix(&mut positions);
    let mut mesh = TriMesh::from_parts(name, positions, tris)?;
    mesh.source_path = Some(path.to_path_buf());
    mesh.auto_rotated = auto_rotated;
    Ok(mesh)
}

fn parse_obj(path: &Path) -> Result<(Vec<Vec3>, Vec<[u32; 3]>, Option<String>), String> {
    let file = fs::File::open(path)
        .map_err(|e| format!("No se pudo abrir {}: {e}", path.display()))?;
    let mut reader = BufReader::new(file);
    let mut positions: Vec<Vec3> = Vec::new();
    let mut tris: Vec<[u32; 3]> = Vec::new();
    let mut object_name: Option<String> = None;
    // Una sola cadena y un solo vector reutilizados: en mallas de millones de
    // líneas, reservar memoria por línea domina el tiempo de carga.
    let mut line = String::new();
    let mut idx: Vec<u32> = Vec::with_capacity(8);
    let mut lineno = 0usize;
    loop {
        line.clear();
        let read = reader
            .read_line(&mut line)
            .map_err(|e| format!("{}: error de lectura en la línea {}: {e}", path.display(), lineno + 1))?;
        if read == 0 {
            break;
        }
        lineno += 1;
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("v") => {
                let x = parts.next().and_then(|s| s.parse::<f32>().ok());
                let y = parts.next().and_then(|s| s.parse::<f32>().ok());
                let z = parts.next().and_then(|s| s.parse::<f32>().ok());
                // El cuarto valor (w) es opcional y se ignora, igual que las líneas `vn`/`vt`.
                if let (Some(x), Some(y), Some(z)) = (x, y, z) {
                    positions.push(vec3(x, y, z));
                }
            }
            Some("vn") | Some("vt") | Some("g") | Some("s") | Some("usemtl") | Some("mtllib") => {}
            Some("o") => {
                if object_name.is_none() {
                    let rest: Vec<&str> = parts.collect();
                    if !rest.is_empty() {
                        object_name = Some(rest.join(" "));
                    }
                }
            }
            Some("f") => {
                idx.clear();
                for token in parts {
                    let head = token.split('/').next().unwrap_or("");
                    if let Ok(raw) = head.parse::<i64>() {
                        if raw > 0 {
                            idx.push((raw - 1) as u32);
                        } else if raw < 0 {
                            let resolved = positions.len() as i64 + raw;
                            if resolved >= 0 {
                                idx.push(resolved as u32);
                            }
                        }
                    }
                }
                if idx.len() >= 3 {
                    for k in 1..idx.len() - 1 {
                        tris.push([idx[0], idx[k], idx[k + 1]]);
                    }
                }
            }
            _ => {}
        }
    }
    Ok((positions, tris, object_name))
}

fn parse_fbx(path: &Path) -> Result<(Vec<Vec3>, Vec<[u32; 3]>, Option<String>), String> {
    use fbxcel::tree::any::AnyTree;
    let file = fs::File::open(path).map_err(|e| format!("No se pudo abrir {}: {e}", path.display()))?;
    let reader = BufReader::new(file);
    let tree = match AnyTree::from_seekable_reader(reader) {
        Ok(AnyTree::V7400(_, tree, _)) => tree,
        Ok(_) => return Err("Versión de FBX no soportada (solo 7.4/7.5)".to_string()),
        Err(e) => return Err(format!("FBX inválido: {e}")),
    };
    let root = tree.root();
    let Some(objects) = root.first_child_by_name("Objects") else {
        return Err("FBX sin nodo Objects".to_string());
    };
    let mut positions: Vec<Vec3> = Vec::new();
    let mut tris: Vec<[u32; 3]> = Vec::new();
    let mut name: Option<String> = None;
    for geom in objects.children_by_name("Geometry") {
        let attrs = geom.attributes();
        // Blender escribe: Geometry: [id, "Nombre\0\x01Geometry", "Mesh"] .?" el tipo está en el índice 2.
        let kind = attrs.iter().find_map(|a| match a {
            fbxcel::low::v7400::AttributeValue::String(s) if s.eq_ignore_ascii_case("Mesh") => Some(s.clone()),
            _ => None,
        });
        if kind.is_none() {
            continue;
        }
        if name.is_none() {
            if let Some(fbxcel::low::v7400::AttributeValue::String(s)) = attrs.get(1) {
                let clean = s.split('\u{0}').next().unwrap_or(s).trim().to_string();
                if !clean.is_empty() {
                    name = Some(clean);
                }
            }
        }
        let base = positions.len() as u32;
        let verts = geom
            .first_child_by_name("Vertices")
            .and_then(|n| n.attributes().first().cloned());
        let flat: Vec<f32> = match verts {
            Some(fbxcel::low::v7400::AttributeValue::ArrF32(v)) => v.into_iter().collect(),
            Some(fbxcel::low::v7400::AttributeValue::ArrF64(v)) => {
                v.into_iter().map(|x| x as f32).collect()
            }
            _ => return Err("FBX: Vertices ausente o con formato no soportado".to_string()),
        };
        if flat.len() % 3 != 0 {
            return Err("FBX: array de vértices no múltiplo de 3".to_string());
        }
        for chunk in flat.chunks_exact(3) {
            positions.push(vec3(chunk[0], chunk[1], chunk[2]));
        }
        let idx = geom
            .first_child_by_name("PolygonVertexIndex")
            .and_then(|n| n.attributes().first().cloned());
        let poly: Vec<i64> = match idx {
            Some(fbxcel::low::v7400::AttributeValue::ArrI32(v)) => {
                v.into_iter().map(|x| x as i64).collect()
            }
            Some(fbxcel::low::v7400::AttributeValue::ArrI64(v)) => v,
            _ => return Err("FBX: PolygonVertexIndex ausente o con formato no soportado".to_string()),
        };
        let mut current: Vec<u32> = Vec::new();
        for raw in poly {
            if raw < 0 {
                let i = (-raw - 1) as u32 + base;
                current.push(i);
                if current.len() >= 3 {
                    for k in 1..current.len() - 1 {
                        tris.push([current[0], current[k], current[k + 1]]);
                    }
                }
                current.clear();
            } else {
                current.push(raw as u32 + base);
            }
        }
    }
    if positions.is_empty() || tris.is_empty() {
        return Err("FBX: no se encontró ninguna malla (Geometry de tipo Mesh)".to_string());
    }
    Ok((positions, tris, name))
}

// STL -----------------------------------------------------------------------

fn parse_stl(path: &Path) -> Result<(Vec<Vec3>, Vec<[u32; 3]>, Option<String>), String> {
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string());
    let data = fs::read(path).map_err(|e| format!("No se pudo leer {}: {e}", path.display()))?;
    // STL ASCII empieza por "solid"; el binario empieza con 80 bytes de cabecera
    // que no deben interpretarse como ASCII (podría contener "solid" por casualidad).
    let is_ascii = data.len() > 5 && data.starts_with(b"solid") && {
        // Si el fichero tiene el tamaño exacto de un STL binario, nos fiamos del binario.
        let n_tris = u32::from_le_bytes([data[84], data[85], data[86], data[87]]) as usize;
        data.len() != 84 + n_tris * 50 && data.windows(12).any(|w| w == b"endsolid")
    };
    let mut positions: Vec<Vec3> = Vec::new();
    let mut tris: Vec<[u32; 3]> = Vec::new();
    if is_ascii {
        let text = String::from_utf8_lossy(&data);
        let mut verts: Vec<Vec3> = Vec::new();
        for line in text.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("vertex") {
                let mut it = rest.split_whitespace();
                let x = it.next().and_then(|s| s.parse::<f32>().ok());
                let y = it.next().and_then(|s| s.parse::<f32>().ok());
                let z = it.next().and_then(|s| s.parse::<f32>().ok());
                if let (Some(x), Some(y), Some(z)) = (x, y, z) {
                    verts.push(vec3(x, y, z));
                    if verts.len() == 3 {
                        tris.push([positions.len() as u32, positions.len() as u32 + 1, positions.len() as u32 + 2]);
                        positions.push(verts.remove(0));
                        positions.push(verts.remove(0));
                        positions.push(verts.remove(0));
                    }
                }
            }
        }
    } else {
        if data.len() < 84 {
            return Err("STL binario truncado (cabecera incompleta)".to_string());
        }
        let n_tris = u32::from_le_bytes([data[84], data[85], data[86], data[87]]) as usize;
        let need = 84 + n_tris * 50;
        if data.len() < need {
            return Err(format!("STL binario truncado: faltan {} bytes", need - data.len()));
        }
        let mut off = 84;
        for _ in 0..n_tris {
            // 12 bytes de normales (se ignoran y se recalculan) + 9 floats de vértices + 2 bytes de atributo.
            let read_f32 = |o: usize| {
                f32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]])
            };
            let base = off + 12;
            positions.push(vec3(read_f32(base), read_f32(base + 4), read_f32(base + 8)));
            positions.push(vec3(read_f32(base + 12), read_f32(base + 16), read_f32(base + 20)));
            positions.push(vec3(read_f32(base + 24), read_f32(base + 28), read_f32(base + 32)));
            tris.push([positions.len() as u32 - 3, positions.len() as u32 - 2, positions.len() as u32 - 1]);
            off += 50;
        }
    }
    if positions.is_empty() {
        return Err("STL vacío o inválido".to_string());
    }
    // Soldar vértices con cuantización fina (el STL guarda cada triángulo por separado).
    let scale = 1e5;
    let mut weld: std::collections::HashMap<(i64, i64, i64), u32> = std::collections::HashMap::with_capacity(positions.len());
    let mut new_positions: Vec<Vec3> = Vec::with_capacity(positions.len());
    let mut remap = vec![0u32; positions.len()];
    for (i, p) in positions.iter().enumerate() {
        let key = ((p.x * scale).round() as i64, (p.y * scale).round() as i64, (p.z * scale).round() as i64);
        if let Some(&j) = weld.get(&key) {
            remap[i] = j;
        } else {
            let j = new_positions.len() as u32;
            new_positions.push(*p);
            weld.insert(key, j);
            remap[i] = j;
        }
    }
    for t in tris.iter_mut() {
        t[0] = remap[t[0] as usize];
        t[1] = remap[t[1] as usize];
        t[2] = remap[t[2] as usize];
    }
    Ok((new_positions, tris, name))
}

// OFF -----------------------------------------------------------------------

fn parse_off(path: &Path) -> Result<(Vec<Vec3>, Vec<[u32; 3]>, Option<String>), String> {
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string());
    let text = fs::read_to_string(path)
        .map_err(|e| format!("No se pudo leer {}: {e}", path.display()))?;
    let mut lines = text
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    let first = lines.next().unwrap_or("");
    if first != "OFF" {
        return Err("OFF: falta el encabezado \"OFF\"".to_string());
    }
    let counts = lines.next().unwrap_or("");
    let mut parts = counts.split_whitespace();
    let nv: usize = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let nf: usize = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut positions = Vec::with_capacity(nv);
    for _ in 0..nv {
        let line = lines.next().ok_or("OFF: menos vértices de los esperados")?;
        let mut p = line.split_whitespace();
        let x = p.next().and_then(|s| s.parse::<f32>().ok()).ok_or("OFF: vértice inválido")?;
        let y = p.next().and_then(|s| s.parse::<f32>().ok()).ok_or("OFF: vértice inválido")?;
        let z = p.next().and_then(|s| s.parse::<f32>().ok()).ok_or("OFF: vértice inválido")?;
        positions.push(vec3(x, y, z));
    }
    let mut tris = Vec::with_capacity(nf * 2);
    for _ in 0..nf {
        let line = lines.next().ok_or("OFF: menos caras de las esperadas")?;
        let mut p = line.split_whitespace();
        let k: usize = p.next().and_then(|s| s.parse().ok()).ok_or("OFF: cara inválida")?;
        let mut idx = Vec::with_capacity(k);
        for _ in 0..k {
            idx.push(p.next().and_then(|s| s.parse::<u32>().ok()).ok_or("OFF: cara inválida")?);
        }
        if idx.len() >= 3 {
            for f in 1..idx.len() - 1 {
                tris.push([idx[0], idx[f], idx[f + 1]]);
            }
        }
    }
    Ok((positions, tris, name))
}

// glTF 2.0 (GLB) -----------------------------------------------------------

fn parse_glb(path: &Path) -> Result<(Vec<Vec3>, Vec<[u32; 3]>, Option<String>), String> {
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string());
    let data = fs::read(path).map_err(|e| format!("No se pudo leer {}: {e}", path.display()))?;
    if data.len() < 12 || &data[0..4] != b"glTF" {
        return Err("GLB: falta la cabecera \"glTF\"".to_string());
    }
    let version = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    if version != 2 {
        return Err(format!("GLB: versi.n no soportada ({version}, se esperaba 2)"));
    }
    let total_len = u32::from_le_bytes([data[8], data[9], data[10], data[11]]) as usize;
    if total_len > data.len() {
        return Err("GLB: longitud declarada mayor que el archivo".to_string());
    }
    // Chunk 0: JSON.
    let mut off = 12;
    if off + 8 > data.len() {
        return Err("GLB: sin chunk JSON".to_string());
    }
    let json_len = u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]) as usize;
    if off + 8 + json_len > data.len() {
        return Err("GLB: chunk JSON truncado".to_string());
    }
    let json_bytes = &data[off + 8..off + 8 + json_len];
    let root: serde_json::Value = serde_json::from_slice(json_bytes)
        .map_err(|e| format!("GLB: JSON inv.lido: {e}"))?;
    off += 8 + json_len;
    // Chunk 1: BIN (opcional pero habitual).
    let bin: &[u8] = if off + 8 <= data.len() && &data[off + 4..off + 8] == b"BIN\x00" {
        let bin_len = u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]) as usize;
        if off + 8 + bin_len > data.len() {
            return Err("GLB: chunk BIN truncado".to_string());
        }
        &data[off + 8..off + 8 + bin_len]
    } else {
        &[]
    };

    let meshes = root
        .get("meshes")
        .and_then(|m| m.as_array())
        .ok_or("GLB: sin meshes")?;
    let primitives = meshes
        .first()
        .and_then(|m| m.get("primitives"))
        .and_then(|p| p.as_array())
        .ok_or("GLB: sin primitives")?;
    let prim = primitives.first().ok_or("GLB: sin primitives")?;
    let accessors = root
        .get("accessors")
        .and_then(|a| a.as_array())
        .ok_or("GLB: sin accessors")?;
    let buffer_views = root
        .get("bufferViews")
        .and_then(|b| b.as_array())
        .ok_or("GLB: sin bufferViews")?;

    let read_accessor = |idx: usize| -> Result<Vec<f32>, String> {
        let acc = accessors
            .get(idx)
            .ok_or_else(|| format!("GLB: accessor {idx} no existe"))?;
        let bv_idx = acc
            .get("bufferView")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| format!("GLB: accessor {idx} sin bufferView"))? as usize;
        let byte_offset = acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let count = acc.get("count").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let ty = acc.get("type").and_then(|v| v.as_str()).unwrap_or("SCALAR");
        let components = match ty {
            "VEC3" => 3usize,
            "VEC4" => 4,
            "SCALAR" => 1,
            "MAT4" => 16,
            _ => return Err(format!("GLB: tipo de accessor no soportado: {ty}")),
        };
        let bv = buffer_views
            .get(bv_idx)
            .ok_or_else(|| format!("GLB: bufferView {bv_idx} no existe"))?;
        let bv_offset = bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let bv_length = bv.get("byteLength").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        if bv_offset + bv_length > bin.len() {
            return Err("GLB: bufferView fuera del BIN chunk".to_string());
        }
        let start = bv_offset + byte_offset;
        if start + count * components * 4 > bin.len() {
            return Err("GLB: datos truncados".to_string());
        }
        let mut out = Vec::with_capacity(count * components);
        for i in 0..count {
            for c in 0..components {
                let elem_off = start + (i * components + c) * 4;
                out.push(f32::from_le_bytes([bin[elem_off], bin[elem_off + 1], bin[elem_off + 2], bin[elem_off + 3]]));
            }
        }
        Ok(out)
    };

    let pos_idx = prim
        .get("attributes")
        .and_then(|a| a.get("POSITION"))
        .and_then(|v| v.as_u64())
        .ok_or("GLB: sin POSITION")? as usize;
    let pos = read_accessor(pos_idx)?;
    if pos.len() % 3 != 0 {
        return Err("GLB: POSITION no es m.ltiplo de 3".to_string());
    }
    let mut positions = Vec::with_capacity(pos.len() / 3);
    for chunk in pos.chunks_exact(3) {
        positions.push(vec3(chunk[0], chunk[1], chunk[2]));
    }

    let mut tris: Vec<[u32; 3]> = Vec::new();
    if let Some(indices) = prim.get("indices") {
        let idx = indices.as_u64().ok_or("GLB: indices inv.lido")? as usize;
        let acc = accessors
            .get(idx)
            .ok_or("GLB: accessor de .ndices no existe")?;
        let component_type = acc.get("componentType").and_then(|v| v.as_u64()).unwrap_or(5123);
        let bv_idx = acc.get("bufferView").and_then(|v| v.as_u64()).ok_or("GLB: .ndice sin bufferView")? as usize;
        let byte_offset = acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let count = acc.get("count").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let bv = buffer_views.get(bv_idx).ok_or("GLB: bufferView de .ndices no existe")?;
        let bv_offset = bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let start = bv_offset + byte_offset;
        let step: usize = match component_type {
            5123 => 2, // UNSIGNED_SHORT
            5125 => 4, // UNSIGNED_INT
            _ => return Err(format!("GLB: componentType de .ndices no soportado: {component_type}")),
        };
        let read_index = |i: usize| -> u32 {
            let o = start + i * step;
            if component_type == 5123 {
                u16::from_le_bytes([bin[o], bin[o + 1]]) as u32
            } else {
                u32::from_le_bytes([bin[o], bin[o + 1], bin[o + 2], bin[o + 3]])
            }
        };
        for i in (0..count).step_by(3) {
            if i + 2 < count {
                tris.push([read_index(i), read_index(i + 1), read_index(i + 2)]);
            }
        }
    }
    if positions.is_empty() {
        return Err("GLB: sin v.rtices".to_string());
    }
    Ok((positions, tris, name))
}

// PLY -----------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum PlyType {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl PlyType {
    fn size(self) -> usize {
        match self {
            PlyType::I8 | PlyType::U8 => 1,
            PlyType::I16 | PlyType::U16 => 2,
            PlyType::I32 | PlyType::U32 | PlyType::F32 => 4,
            PlyType::F64 => 8,
        }
    }
    fn from_name(s: &str) -> Option<Self> {
        Some(match s {
            "char" | "int8" => PlyType::I8,
            "uchar" | "uint8" => PlyType::U8,
            "short" | "int16" => PlyType::I16,
            "ushort" | "uint16" => PlyType::U16,
            "int" | "int32" => PlyType::I32,
            "uint" | "uint32" => PlyType::U32,
            "float" | "float32" => PlyType::F32,
            "double" | "float64" => PlyType::F64,
            _ => return None,
        })
    }
}

struct PlyProp {
    name: String,
    ty: PlyType,
}

struct PlyElem {
    name: String,
    count: usize,
    props: Vec<PlyProp>,
    list_count_ty: Option<PlyType>,
    list_item_ty: Option<PlyType>,
    list_prop_name: String,
}

fn parse_ply(path: &Path) -> Result<(Vec<Vec3>, Vec<[u32; 3]>, Option<String>), String> {
    let bytes = fs::read(path).map_err(|e| format!("No se pudo leer {}: {e}", path.display()))?;
    let header_end = find_subslice(&bytes, b"end_header")
        .ok_or_else(|| "PLY sin cabecera end_header".to_string())?;
    let mut data_start = header_end + b"end_header".len();
    while data_start < bytes.len() && (bytes[data_start] == b'\r' || bytes[data_start] == b'\n') {
        data_start += 1;
    }
    let header = std::str::from_utf8(&bytes[..header_end])
        .map_err(|_| "Cabecera PLY no válida".to_string())?;
    let mut format = String::new();
    let mut elems: Vec<PlyElem> = Vec::new();
    for line in header.lines() {
        let line = line.trim();
        let mut it = line.split_whitespace();
        match it.next() {
            Some("format") => {
                if let Some(f) = it.next() {
                    format = f.to_string();
                }
            }
            Some("element") => {
                let name = it.next().unwrap_or("").to_string();
                let count = it.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                elems.push(PlyElem {
                    name,
                    count,
                    props: Vec::new(),
                    list_count_ty: None,
                    list_item_ty: None,
                    list_prop_name: String::new(),
                });
            }
            Some("property") => {
                let Some(elem) = elems.last_mut() else { continue };
                let first = it.next().unwrap_or("");
                if first == "list" {
                    let ct = it.next().and_then(PlyType::from_name);
                    let it_ty = it.next().and_then(PlyType::from_name);
                    let pname = it.next().unwrap_or("vertex_indices").to_string();
                    elem.list_count_ty = ct;
                    elem.list_item_ty = it_ty;
                    elem.list_prop_name = pname;
                } else if let (Some(ty), Some(name)) = (PlyType::from_name(first), it.next()) {
                    elem.props.push(PlyProp {
                        name: name.to_string(),
                        ty,
                    });
                }
            }
            _ => {}
        }
    }

    if format == "ascii" {
        let text = std::str::from_utf8(&bytes[data_start..])
            .map_err(|_| "PLY ASCII no válido".to_string())?;
        parse_ply_ascii(text, &elems)
    } else if format == "binary_little_endian" || format == "binary_big_endian" {
        parse_ply_binary(&bytes[data_start..], &elems, format == "binary_big_endian")
    } else {
        Err(format!("Formato PLY no admitido: {format}"))
    }
}

fn parse_ply_ascii(
    text: &str,
    elems: &[PlyElem],
) -> Result<(Vec<Vec3>, Vec<[u32; 3]>, Option<String>), String> {
    let vcount = elems.iter().find(|e| e.name == "vertex").map(|e| e.count).unwrap_or(0);
    let fcount = elems.iter().find(|e| e.name == "face").map(|e| e.count).unwrap_or(0);
    let mut positions: Vec<Vec3> = Vec::with_capacity(vcount);
    let mut tris: Vec<[u32; 3]> = Vec::with_capacity(fcount);
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    for elem in elems {
        for _ in 0..elem.count {
            let Some(line) = lines.next() else { return Err("PLY truncado".to_string()) };
            let vals: Vec<&str> = line.split_whitespace().collect();
            if elem.name == "vertex" {
                let mut xyz = [0.0f32; 3];
                let mut cursor = 0;
                for prop in &elem.props {
                    if cursor >= vals.len() {
                        break;
                    }
                    let v = vals[cursor].parse::<f64>().unwrap_or(0.0) as f32;
                    cursor += 1;
                    match prop.name.as_str() {
                        "x" => xyz[0] = v,
                        "y" => xyz[1] = v,
                        "z" => xyz[2] = v,
                        _ => {}
                    }
                }
                positions.push(vec3(xyz[0], xyz[1], xyz[2]));
            } else if elem.name == "face" {
                let vals: Vec<i64> = vals.iter().filter_map(|v| v.parse::<i64>().ok()).collect();
                if vals.is_empty() {
                    continue;
                }
                let n = vals[0].max(0) as usize;
                let base = 1;
                if vals.len() >= base + n {
                    let mut idx: Vec<u32> = Vec::new();
                    for k in 0..n {
                        idx.push(vals[base + k].max(0) as u32);
                    }
                    if idx.len() >= 3 {
                        for k in 1..idx.len() - 1 {
                            tris.push([idx[0], idx[k], idx[k + 1]]);
                        }
                    }
                }
            }
        }
    }
    Ok((positions, tris, None))
}

fn parse_ply_binary(
    data: &[u8],
    elems: &[PlyElem],
    big_endian: bool,
) -> Result<(Vec<Vec3>, Vec<[u32; 3]>, Option<String>), String> {
    let vcount = elems.iter().find(|e| e.name == "vertex").map(|e| e.count).unwrap_or(0);
    let fcount = elems.iter().find(|e| e.name == "face").map(|e| e.count).unwrap_or(0);
    let mut positions: Vec<Vec3> = Vec::with_capacity(vcount);
    let mut tris: Vec<[u32; 3]> = Vec::with_capacity(fcount);
    let mut off = 0usize;
    for elem in elems {
        for _ in 0..elem.count {
            if elem.name == "vertex" {
                let mut xyz = [0.0f32; 3];
                for prop in &elem.props {
                    if off + prop.ty.size() > data.len() {
                        return Err("PLY binario truncado".to_string());
                    }
                    let v = read_num(data, &mut off, prop.ty, big_endian) as f32;
                    match prop.name.as_str() {
                        "x" => xyz[0] = v,
                        "y" => xyz[1] = v,
                        "z" => xyz[2] = v,
                        _ => {}
                    }
                }
                positions.push(vec3(xyz[0], xyz[1], xyz[2]));
            } else if elem.name == "face" {
                let cty = elem.list_count_ty.unwrap_or(PlyType::U8);
                let ity = elem.list_item_ty.unwrap_or(PlyType::I32);
                if off + cty.size() > data.len() {
                    return Err("PLY binario truncado".to_string());
                }
                let n = read_num(data, &mut off, cty, big_endian).max(0.0) as usize;
                // Abanico directo, sin un Vec por cara: en modelos grandes
                // cada cara reservaba memoria y eso pesaba más que leer bytes.
                let mut first = 0u32;
                let mut prev = 0u32;
                for k in 0..n {
                    if off + ity.size() > data.len() {
                        return Err("PLY binario truncado".to_string());
                    }
                    let v = read_num(data, &mut off, ity, big_endian).max(0.0) as u32;
                    if k == 0 {
                        first = v;
                    } else if k == 1 {
                        prev = v;
                    } else {
                        tris.push([first, prev, v]);
                        prev = v;
                    }
                }
            } else {
                // Skip other elements.
                for prop in &elem.props {
                    off += prop.ty.size();
                }
            }
        }
    }
    Ok((positions, tris, None))
}

fn read_num(data: &[u8], off: &mut usize, ty: PlyType, big_endian: bool) -> f64 {
    let size = ty.size();
    if *off + size > data.len() {
        *off = data.len();
        return 0.0;
    }
    let raw = &data[*off..*off + size];
    *off += size;
    let mut b = [0u8; 8];
    b[..size].copy_from_slice(raw);
    if big_endian {
        b[..size].reverse();
    }
    match ty {
        PlyType::I8 => b[0] as i8 as f64,
        PlyType::U8 => b[0] as u8 as f64,
        PlyType::I16 => i16::from_le_bytes([b[0], b[1]]) as f64,
        PlyType::U16 => u16::from_le_bytes([b[0], b[1]]) as f64,
        PlyType::I32 => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
        PlyType::U32 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
        PlyType::F32 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
        PlyType::F64 => f64::from_le_bytes(b),
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

// ---------------------------------------------------------------------------
// Sample meshes
// ---------------------------------------------------------------------------

fn gauss(x: f32, center: f32, sigma: f32) -> f32 {
    let d = (x - center) / sigma;
    (-d * d).exp()
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn hash_noise(p: Vec3) -> f32 {
    let s = (p.x * 127.1 + p.y * 311.7 + p.z * 74.7).sin() * 43758.5453;
    s - s.floor() - 0.5
}

/// A stylized study head, built as a deformed UV sphere. Original form: no
/// scan data or third-party model is involved.
pub fn generate_study_head() -> TriMesh {
    let segs: usize = 112;
    let rings: usize = 72;
    let mut positions: Vec<Vec3> = Vec::new();
    let mut tris: Vec<[u32; 3]> = Vec::new();

    positions.push(sculpt_head(Vec3::Y));
    let top = 0u32;
    for r in 1..rings {
        let phi = std::f32::consts::PI * r as f32 / rings as f32;
        let y = phi.cos();
        let rad = phi.sin();
        for s in 0..segs {
            let theta = std::f32::consts::TAU * s as f32 / segs as f32;
            let u = vec3(rad * theta.cos(), y, rad * theta.sin());
            positions.push(sculpt_head(u));
        }
    }
    positions.push(sculpt_head(-Vec3::Y));
    let bottom = (positions.len() - 1) as u32;

    for s in 0..segs {
        let a = 1 + s as u32;
        let b = 1 + ((s + 1) % segs) as u32;
        tris.push([top, b, a]);
    }
    for r in 0..rings - 2 {
        let base = 1 + r * segs;
        for s in 0..segs {
            let a = (base + s) as u32;
            let b = (base + (s + 1) % segs) as u32;
            let c = (base + segs + (s + 1) % segs) as u32;
            let d = (base + segs + s) as u32;
            tris.push([a, b, c]);
            tris.push([a, c, d]);
        }
    }
    let last = 1 + (rings - 2) * segs;
    for s in 0..segs {
        let a = (last + s) as u32;
        let b = (last + (s + 1) % segs) as u32;
        tris.push([bottom, a, b]);
    }

    // Outward winding check (the UV sphere above is already outward, but keep
    // the data honest if the deformation folds a face).
    if signed_volume(&positions, &tris) < 0.0 {
        for t in tris.iter_mut() {
            t.swap(1, 2);
        }
    }
    let mut mesh = TriMesh::from_parts("estudio_cabeza", positions, tris)
        .unwrap_or_else(|_| panic!("sample head failed"));
    mesh.display_name = "Cabeza de estudio".to_string();
    mesh
}

fn sculpt_head(u: Vec3) -> Vec3 {
    let mut p = vec3(u.x * 0.60, u.y * 0.82, u.z * 0.66);
    // Jaw taper and a touch of chin length.
    if p.y < 0.0 {
        let t = (-p.y / 0.82).clamp(0.0, 1.0);
        p.x *= 1.0 - 0.40 * t * t;
        p.z *= 1.0 - 0.08 * t * t;
        p.y -= 0.05 * t * t;
    }
    // Flatten the back of the skull a little.
    if p.z < 0.0 {
        p.z *= 0.90;
    }
    // Brow ridge.
    let brow = gauss(p.x, 0.0, 0.34) * gauss(p.y, 0.20, 0.09) * smoothstep(0.1, 0.5, p.z);
    p.z += 0.035 * brow;
    // Eye sockets.
    for sx in [-1.0f32, 1.0] {
        let e = gauss(p.x, sx * 0.205, 0.085)
            * gauss(p.y, 0.085, 0.075)
            * smoothstep(0.2, 0.5, p.z);
        p.z -= 0.030 * e;
    }
    // Nose bridge and tip.
    let nose = gauss(p.x, 0.0, 0.075)
        * gauss(p.y, -0.075, 0.20)
        * smoothstep(0.38, 0.56, p.z);
    p.z += 0.125 * nose;
    // Nostril wings.
    for sx in [-1.0f32, 1.0] {
        let w = gauss(p.x, sx * 0.095, 0.055) * gauss(p.y, -0.20, 0.055)
            * smoothstep(0.35, 0.55, p.z);
        p.z += 0.035 * w;
    }
    // Cheekbones.
    for sx in [-1.0f32, 1.0] {
        let c = gauss(p.x, sx * 0.31, 0.12) * gauss(p.y, -0.13, 0.11);
        p.z += 0.030 * c;
        p.x += sx * 0.020 * c;
    }
    // Mouth line and lower lip.
    let mouth = gauss(p.x, 0.0, 0.17) * gauss(p.y, -0.345, 0.045) * smoothstep(0.3, 0.55, p.z);
    p.z -= 0.026 * mouth;
    let lip = gauss(p.x, 0.0, 0.13) * gauss(p.y, -0.40, 0.04) * smoothstep(0.3, 0.55, p.z);
    p.z += 0.018 * lip;
    // Chin.
    let chin = gauss(p.x, 0.0, 0.13) * gauss(p.y, -0.56, 0.10) * smoothstep(0.0, 0.4, p.z);
    p.z += 0.045 * chin;
    // Ears.
    for sx in [-1.0f32, 1.0] {
        let e = gauss(p.x, sx * 0.585, 0.09)
            * gauss(p.y, -0.02, 0.14)
            * gauss(p.z, 0.0, 0.12);
        p.x += sx * 0.075 * e;
        p.z += 0.010 * e;
    }
    // Fine surface variation (clay pores), deliberately tiny.
    let n = hash_noise(u * 16.0) * 0.0035 + hash_noise(u * 5.0) * 0.004;
    p + u * n
}

pub fn generate_study_torus() -> TriMesh {
    let segs = 96usize;
    let sides = 40usize;
    let major = 0.72f32;
    let minor = 0.27f32;
    let mut positions = Vec::new();
    let mut tris = Vec::new();
    for i in 0..segs {
        let u = std::f32::consts::TAU * i as f32 / segs as f32;
        for j in 0..sides {
            let v = std::f32::consts::TAU * j as f32 / sides as f32;
            let r = major + minor * v.cos();
            positions.push(vec3(r * u.cos(), minor * v.sin(), r * u.sin()));
        }
    }
    for i in 0..segs {
        let i2 = (i + 1) % segs;
        for j in 0..sides {
            let j2 = (j + 1) % sides;
            let a = (i * sides + j) as u32;
            let b = (i2 * sides + j) as u32;
            let c = (i2 * sides + j2) as u32;
            let d = (i * sides + j2) as u32;
            tris.push([a, b, c]);
            tris.push([a, c, d]);
        }
    }
    if signed_volume(&positions, &tris) < 0.0 {
        for t in tris.iter_mut() {
            t.swap(1, 2);
        }
    }
    let mut mesh = TriMesh::from_parts("anillo", positions, tris).unwrap_or_else(|_| panic!("torus"));
    mesh.display_name = "Anillo de estudio".to_string();
    mesh
}

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

pub fn export_obj(
    path: &Path,
    verts: &[Vec3],
    faces: &[[u32; 4]],
    source_name: &str,
) -> Result<usize, String> {
    let mut s = String::new();
    s.push_str("# rept 1 - malla retopologizada\n");
    s.push_str(&format!("# modelo base: {}\n", source_name));
    s.push_str(&format!("o {}_retopo\n", obj_token(source_name)));
    for p in verts {
        s.push_str(&format!("v {:.6} {:.6} {:.6}\n", p.x, p.y, p.z));
    }
    // Normales por vértice: media de las normales de las caras que tocan el vértice.
    let mut vnormals = vec![Vec3::ZERO; verts.len()];
    for f in faces {
        let i0 = f[0] as usize;
        let i1 = f[1] as usize;
        let i2 = f[2] as usize;
        if i0 >= verts.len() || i1 >= verts.len() || i2 >= verts.len() {
            continue;
        }
        let n = (verts[i1] - verts[i0]).cross(verts[i2] - verts[i0]);
        if n.length_squared() < 1e-20 {
            continue;
        }
        let n = n.normalize();
        for &vi in f {
            let i = vi as usize;
            if i < vnormals.len() {
                vnormals[i] += n;
            }
        }
    }
    for n in &vnormals {
        let n = if n.length_squared() < 1e-20 {
            vec3(0.0, 0.0, 1.0)
        } else {
            n.normalize()
        };
        s.push_str(&format!("vn {:.6} {:.6} {:.6}\n", n.x, n.y, n.z));
    }
    for f in faces {
        let f0 = f[0] + 1;
        let f1 = f[1] + 1;
        let f2 = f[2] + 1;
        let f3 = f[3] + 1;
        if f[2] == f[3] {
            s.push_str(&format!("f {0}//{0} {1}//{1} {2}//{2}\n", f0, f1, f2));
        } else {
            s.push_str(&format!("f {0}//{0} {1}//{1} {2}//{2} {3}//{3}\n", f0, f1, f2, f3));
        }
    }
    fs::write(path, &s).map_err(|e| format!("No se pudo escribir {}: {e}", path.display()))?;
    Ok(s.len())
}

pub fn export_ply(
    path: &Path,
    verts: &[Vec3],
    faces: &[[u32; 4]],
    source_name: &str,
) -> Result<usize, String> {
    let mut s = String::new();
    s.push_str("ply\nformat ascii 1.0\n");
    s.push_str(&format!("comment rept 1 - retopologia de {}\n", source_name));
    s.push_str(&format!("element vertex {}\n", verts.len()));
    s.push_str("property float x\nproperty float y\nproperty float z\n");
    s.push_str(&format!("element face {}\n", faces.len()));
    s.push_str("property list uchar int vertex_indices\nend_header\n");
    for p in verts {
        s.push_str(&format!("{:.6} {:.6} {:.6}\n", p.x, p.y, p.z));
    }
    for f in faces {
        if f[2] == f[3] {
            s.push_str(&format!("3 {} {} {}\n", f[0], f[1], f[2]));
        } else {
            s.push_str(&format!("4 {} {} {} {}\n", f[0], f[1], f[2], f[3]));
        }
    }
    fs::write(path, &s).map_err(|e| format!("No se pudo escribir {}: {e}", path.display()))?;
    Ok(s.len())
}

// FBX 7.4 binario mínimo: cabecera, ajustes globales (eje Y, unidades cm),
// definiciones, Objects (Geometry + Model) y conexiones. Lo entienden
// Blender, Maya y cualquier importador FBX 7.x.
pub fn export_fbx(
    path: &Path,
    verts: &[Vec3],
    faces: &[[u32; 4]],
    source_name: &str,
) -> Result<usize, String> {
    use fbxcel::{
        low::{v7400::AttributeValue, FbxVersion},
        write_v7400_binary,
        writer::v7400::binary::Writer,
    };

    let verts_f64: Vec<f64> = verts
        .iter()
        .flat_map(|v| [v.x as f64, v.y as f64, v.z as f64])
        .collect();
    // PolygonVertexIndex: índice del último vértice del polígono negado y menos 1.
    let mut pvid: Vec<i32> = Vec::with_capacity(faces.len() * 4);
    for f in faces {
        if f[2] == f[3] {
            pvid.push(f[0] as i32);
            pvid.push(f[1] as i32);
            pvid.push(-(f[2] as i32) - 1);
        } else {
            pvid.push(f[0] as i32);
            pvid.push(f[1] as i32);
            pvid.push(f[2] as i32);
            pvid.push(-(f[3] as i32) - 1);
        }
    }
    // Normales por vértice (promedio de caras).
    let mut vnormals = vec![Vec3::ZERO; verts.len()];
    for f in faces {
        let i0 = f[0] as usize;
        let i1 = f[1] as usize;
        let i2 = f[2] as usize;
        if i0 >= verts.len() || i1 >= verts.len() || i2 >= verts.len() {
            continue;
        }
        let n = (verts[i1] - verts[i0]).cross(verts[i2] - verts[i0]);
        if n.length_squared() < 1e-20 {
            continue;
        }
        let n = n.normalize();
        for &vi in f {
            let i = vi as usize;
            if i < vnormals.len() {
                vnormals[i] += n;
            }
        }
    }
    let normals: Vec<f64> = vnormals
        .iter()
        .map(|n| {
            if n.length_squared() < 1e-20 {
                vec3(0.0, 0.0, 1.0)
            } else {
                n.normalize()
            }
        })
        .flat_map(|n| [n.x as f64, n.y as f64, n.z as f64])
        .collect();

    let geom_id: i64 = 0x5EED_0001;
    let model_id: i64 = 0x5EED_0002;
    let name = obj_token(source_name);
    // Blender espera "Nombre\x00\x01Clase" en el segundo atributo de Geometry/Model.
    let geom_name = format!("{name}\u{0}\u{1}Geometry");
    let model_name = format!("{name}\u{0}\u{1}Model");

    let mut writer = Writer::new(
        std::io::Cursor::new(Vec::<u8>::new()),
        FbxVersion::V7_4,
    )
    .map_err(|e| format!("FBX: no se pudo crear el escritor: {e}"))?;

    write_v7400_binary!(
        writer = writer,
        tree = {
            FBXHeaderExtension: {
                FBXHeaderVersion: [1003i32] {},
                FBXVersion: [7400i32] {},
                CreationTime: ["1970-01-01 00:00:00:000".to_string()] {},
                Creator: ["rept 1 - estudio de retopologia".to_string()] {},
            },
            GlobalSettings: {
                Version: [1000i32] {},
                Properties70: {
                    P: ["UpAxis", "int", "Integer", "", 1i32] {},
                    P: ["UpAxisSign", "int", "Integer", "", 1i32] {},
                    P: ["FrontAxis", "int", "Integer", "", 2i32] {},
                    P: ["FrontAxisSign", "int", "Integer", "", 1i32] {},
                    P: ["CoordAxis", "int", "Integer", "", 0i32] {},
                    P: ["CoordAxisSign", "int", "Integer", "", 1i32] {},
                    P: ["UnitScaleFactor", "double", "Number", "", 1.0f64] {},
                },
            },
            Definitions: {
                Version: [100i32] {},
                Count: [2i32] {},
                ObjectType: ["Model", "Count", 1i32] {},
                ObjectType: ["Geometry", "Count", 1i32] {},
            },
            Objects: {
                Geometry: (vec![geom_id.into(), geom_name.into(), "Mesh".to_string().into()]) {
                    Vertices: (vec![AttributeValue::ArrF64(verts_f64)]) {},
                    PolygonVertexIndex: (vec![AttributeValue::ArrI32(pvid)]) {},
                    LayerElementNormal: [0i32] {
                        Version: [101i32] {},
                        Name: ["".to_string()] {},
                        MappingInformationType: ["ByVertex".to_string()] {},
                        ReferenceInformationType: ["Direct".to_string()] {},
                        Normals: (vec![AttributeValue::ArrF64(normals)]) {},
                    },
                },
                Model: (vec![model_id.into(), model_name.into(), "Mesh".to_string().into()]) {
                    Version: [232i32] {},
                    DefaultAttributeIndex: [0i32] {},
                    Properties70: {
                        P: ["Lcl Translation", "Lcl Translation", "", "A", 0.0f64, 0.0f64, 0.0f64] {},
                        P: ["Lcl Rotation", "Lcl Rotation", "", "A", 0.0f64, 0.0f64, 0.0f64] {},
                        P: ["Lcl Scaling", "Lcl Scaling", "", "A", 1.0f64, 1.0f64, 1.0f64] {},
                    },
                },
            },
            Connections: {
                C: ["OO", geom_id, model_id] {},
                C: ["OO", model_id, 0i64] {},
            },
        },
    )
    .map_err(|e| format!("FBX: error al escribir nodos: {e}"))?;

    let bytes = writer
        .finalize_and_flush(&Default::default())
        .map_err(|e| format!("FBX: error al finalizar el archivo: {e}"))?
        .into_inner();
    let len = bytes.len();
    fs::write(path, &bytes).map_err(|e| format!("No se pudo escribir {}: {e}", path.display()))?;
    Ok(len)
}

pub fn export_stl(
    path: &Path,
    verts: &[Vec3],
    faces: &[[u32; 4]],
    _source_name: &str,
) -> Result<usize, String> {
    let tri_count: u32 = faces
        .iter()
        .map(|f| if f[2] == f[3] { 1u32 } else { 2u32 })
        .sum();
    let mut out: Vec<u8> = Vec::with_capacity(84 + tri_count as usize * 50);
    out.extend_from_slice(&[0u8; 80]);
    out.extend_from_slice(&tri_count.to_le_bytes());
    let tri = |a: Vec3, b: Vec3, c: Vec3| -> [u8; 50] {
        let mut n = (b - a).cross(c - a);
        n = if n.length_squared() < 1e-20 { vec3(0.0, 0.0, 1.0) } else { n.normalize() };
        let mut buf = [0u8; 50];
        let mut w = |o: usize, v: f32| buf[o..o + 4].copy_from_slice(&v.to_le_bytes());
        w(0, n.x); w(4, n.y); w(8, n.z);
        w(12, a.x); w(16, a.y); w(20, a.z);
        w(24, b.x); w(28, b.y); w(32, b.z);
        w(36, c.x); w(40, c.y); w(44, c.z);
        buf
    };
    for f in faces {
        let p = [
            verts[f[0] as usize],
            verts[f[1] as usize],
            verts[f[2] as usize],
            verts[f[3] as usize],
        ];
        out.extend_from_slice(&tri(p[0], p[1], p[2]));
        if f[2] != f[3] {
            out.extend_from_slice(&tri(p[0], p[2], p[3]));
        }
    }
    let len = out.len();
    fs::write(path, &out).map_err(|e| format!("No se pudo escribir {}: {e}", path.display()))?;
    Ok(len)
}

pub fn export_off(
    path: &Path,
    verts: &[Vec3],
    faces: &[[u32; 4]],
    _source_name: &str,
) -> Result<usize, String> {
    let mut s = String::with_capacity(64 + verts.len() * 32 + faces.len() * 20);
    s.push_str("OFF\n");
    s.push_str(&format!("{} {} 0\n", verts.len(), faces.len()));
    for p in verts {
        s.push_str(&format!("{:.6} {:.6} {:.6}\n", p.x, p.y, p.z));
    }
    for f in faces {
        if f[2] == f[3] {
            s.push_str(&format!("3 {} {} {}\n", f[0], f[1], f[2]));
        } else {
            s.push_str(&format!("4 {} {} {} {}\n", f[0], f[1], f[2], f[3]));
        }
    }
    fs::write(path, &s).map_err(|e| format!("No se pudo escribir {}: {e}", path.display()))?;
    Ok(s.len())
}

/// Escapa lo mínimo para meter un nombre de modelo dentro del JSON del GLB.
fn json_escape_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

pub fn export_glb(
    path: &Path,
    verts: &[Vec3],
    faces: &[[u32; 4]],
    source_name: &str,
) -> Result<usize, String> {
    // glTF 2.0 en formato GLB: chunk JSON + chunk BIN ("glTF" magic).
    // Un nodo, una malla, posiciones, .ndices u16 y normales por v.rtice.

    fn build_json(verts: &[Vec3], faces: &[[u32; 4]], source_name: &str) -> (String, Vec<u8>) {
        let v = verts.len();
        let v_min = [verts.iter().map(|p| p.x).fold(f32::INFINITY, f32::min),
                     verts.iter().map(|p| p.y).fold(f32::INFINITY, f32::min),
                     verts.iter().map(|p| p.z).fold(f32::INFINITY, f32::min)];
        let v_max = [verts.iter().map(|p| p.x).fold(f32::NEG_INFINITY, f32::max),
                     verts.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max),
                     verts.iter().map(|p| p.z).fold(f32::NEG_INFINITY, f32::max)];

        // Posiciones y normales intercaladas: pos (12B) + normal (12B) por v.rtice.
        let mut pos_norm: Vec<f32> = Vec::with_capacity(v * 6);
        let mut vnormals = vec![Vec3::ZERO; v];
        for f in faces {
            let p0 = verts[f[0] as usize];
            let p1 = verts[f[1] as usize];
            let p2 = verts[f[2] as usize];
            let n = (p1 - p0).cross(p2 - p0);
            if n.length_squared() < 1e-20 {
                continue;
            }
            let n = n.normalize();
            for &vi in f {
                vnormals[vi as usize] += n;
            }
        }
        for (i, p) in verts.iter().enumerate() {
            pos_norm.push(p.x);
            pos_norm.push(p.y);
            pos_norm.push(p.z);
            let n = vnormals[i];
            let n = if n.length_squared() < 1e-20 {
                vec3(0.0, 0.0, 1.0)
            } else {
                n.normalize()
            };
            pos_norm.push(n.x);
            pos_norm.push(n.y);
            pos_norm.push(n.z);
        }

        // Indices (el quad se triangula en abanico; triangulos se saltan).
        let mut indices: Vec<u16> = Vec::with_capacity(faces.len() * 6);
        for f in faces {
            indices.push(f[0] as u16);
            indices.push(f[1] as u16);
            indices.push(f[2] as u16);
            if f[2] != f[3] {
                indices.push(f[0] as u16);
                indices.push(f[2] as u16);
                indices.push(f[3] as u16);
            }
        }

        let mut bin: Vec<u8> = Vec::with_capacity(pos_norm.len() * 4 + indices.len() * 2);
        for x in &pos_norm {
            bin.extend_from_slice(&x.to_le_bytes());
        }
        for i in &indices {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        let pos_norm_bytes = pos_norm.len() * 4;
        let json = format!(
            r#"{{"asset":{{"version":"2.0","generator":"rept 1 - estudio de retopologia"}},"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0,"name":"{name}"}}],"materials":[{{"name":"retopo","pbrMetallicRoughness":{{"baseColorFactor":[0.35,0.9,0.8,1.0],"metallicFactor":0.0,"roughnessFactor":0.8}}}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1}},"indices":2,"material":0,"mode":4}}]}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":{},"type":"VEC3","max":[{},{},{}],"min":[{},{},{}]}},{{"bufferView":0,"byteOffset":12,"componentType":5126,"count":{},"type":"VEC3","max":[1.0,1.0,1.0],"min":[-1.0,-1.0,-1.0]}},{{"bufferView":1,"componentType":5123,"count":{},"type":"SCALAR","max":[{}],"min":[0]}}],"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":{},"byteStride":24}},{{"buffer":0,"byteOffset":{},"byteLength":{},"byteStride":2}}],"buffers":[{{"byteLength":{}}}]}}"#,
            v,
            v_max[0], v_max[1], v_max[2],
            v_min[0], v_min[1], v_min[2],
            v,
            indices.len(),
            v.saturating_sub(1),
            pos_norm_bytes,
            pos_norm_bytes,
            indices.len() * 2,
            bin.len(),
            name = json_escape_str(source_name),
        );
        (json, bin)
    }

    let (json, bin) = build_json(verts, faces, source_name);
    let json_bytes = json.as_bytes();

    let json_padded_len = (json_bytes.len() + 3) & !3;
    let bin_padded_len = (bin.len() + 3) & !3;

    let mut glb: Vec<u8> = Vec::with_capacity(12 + 8 + json_padded_len + 8 + bin_padded_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes()); // versi.n 2
    glb.extend_from_slice(&0u32.to_le_bytes()); // tama.o total, se rellena al final

    glb.extend_from_slice(&(json_padded_len as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(json_bytes);
    for _ in json_bytes.len()..json_padded_len {
        glb.push(0x20);
    }

    glb.extend_from_slice(&(bin_padded_len as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\x00");
    glb.extend_from_slice(&bin);
    for _ in bin.len()..bin_padded_len {
        glb.push(0x00);
    }

    let total = glb.len() as u32;
    glb[8..12].copy_from_slice(&total.to_le_bytes());
    let len = glb.len();
    fs::write(path, &glb).map_err(|e| format!("No se pudo escribir {}: {e}", path.display()))?;
    Ok(len)
}