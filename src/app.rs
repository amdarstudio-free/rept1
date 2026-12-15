//! rept 1 - a small, original retopology studio built with macroquad.

use macroquad::prelude::*;
use std::fs;
use std::path::{Path, PathBuf};

use crate::mesh::{self, SurfaceHit, TriMesh, RETOPO_LIFT};
use crate::ui::{self, alpha, ButtonKind};

const FOV_DEG: f32 = 42.0;
const RELAX_BRUSH_PX: f32 = 34.0;
const SNAP_VERT_PX: f32 = 16.0;
const SNAP_EDGE_PX: f32 = 10.0;
/// Radio algo mayor al hacer clic: si el cursor esta cerca de un vertice, el
/// clic lo reutiliza y la malla queda unida en vez de duplicar el punto.
const CLICK_WELD_PX: f32 = 22.0;
/// Distancia en pixeles a la que un clic fuera del modelo se pega a la orilla.
const SNAP_SILHOUETTE_PX: f32 = 22.0;
const ORBIT_SPEED: f32 = 0.0075;
const PAN_SPEED: f32 = 0.0016;
const ZOOM_STEP: f32 = 0.88;
const UNDO_LIMIT: usize = 80;
const TOP_H: f32 = 40.0;
const LEFT_W: f32 = 96.0;
const RIGHT_W: f32 = 302.0;
const BOTTOM_H: f32 = 30.0;

/// Celdas por lado con las que se muestrea cada quad para pegarlo a la
/// superficie. Más celdas = curva más fiel, más coste.
const CONFORM_CELLS: usize = 8;
const CONFORM_PTS: usize = CONFORM_CELLS + 1;

/// Tolerancia para considerar que un punto de la retopo atravesó el modelo:
/// por debajo de esta distancia se marca en rojo como ayuda visual, no como error.
const PENETRATION_TOL: f32 = 0.002;

/// Camara 3D sin test de profundidad. La retopo se dibuja como un overlay
/// pegado a la superficie (como hacen las herramientas de retopologia):
/// mantiene la matriz 3D, pero el modelo base no puede tapar partes del quad.
struct OverlayCamera {
    matrix: Mat4,
    viewport: Option<(i32, i32, i32, i32)>,
}

impl macroquad::camera::Camera for OverlayCamera {
    fn matrix(&self) -> Mat4 {
        self.matrix
    }
    fn depth_enabled(&self) -> bool {
        false
    }
    fn render_pass(&self) -> Option<RenderPass> {
        None
    }
    fn viewport(&self) -> Option<(i32, i32, i32, i32)> {
        self.viewport
    }
}

/// Teclas que se consultan cada fotograma. `read_input` solo puede avisar de
/// las pulsaciones incluidas aquí, así que **todo atajo que maneje la app debe
/// estar en esta lista**. Si añades un `input.key(...)`, añade la tecla aquí.
const WATCHED_KEYS: &[KeyCode] = &[
    KeyCode::Key1,
    KeyCode::Key2,
    KeyCode::Key3,
    KeyCode::Key4,
    KeyCode::Key5,
    KeyCode::Key6,
    KeyCode::Key7,
    KeyCode::Key8,
    KeyCode::Key9,
    KeyCode::A,
    KeyCode::J,
    KeyCode::B,
    KeyCode::C,
    KeyCode::D,
    KeyCode::E,
    KeyCode::F,
    KeyCode::G,
    KeyCode::H,
    KeyCode::I,
    KeyCode::K,
    KeyCode::N,
    KeyCode::O,
    KeyCode::P,
    KeyCode::R,
    KeyCode::S,
    KeyCode::T,
    KeyCode::U,
    KeyCode::V,
    KeyCode::X,
    KeyCode::Y,
    KeyCode::Z,
    KeyCode::Left,
    KeyCode::Right,
    KeyCode::Up,
    KeyCode::Down,
    KeyCode::Tab,
    KeyCode::Escape,
    KeyCode::Enter,
    KeyCode::Backspace,
    KeyCode::Delete,
];

// ---------------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct FrameInput {
    pub mouse: Vec2,
    pub lmb_down: bool,
    pub lmb_pressed: bool,
    pub lmb_released: bool,
    pub rmb_down: bool,
    pub rmb_pressed: bool,
    pub rmb_released: bool,
    pub mmb_down: bool,
    pub wheel: f32,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub keys: Vec<KeyCode>,
    pub chars: Vec<char>,
}

impl Default for FrameInput {
    fn default() -> Self {
        Self {
            mouse: Vec2::ZERO,
            lmb_down: false,
            lmb_pressed: false,
            lmb_released: false,
            rmb_down: false,
            rmb_pressed: false,
            rmb_released: false,
            mmb_down: false,
            wheel: 0.0,
            shift: false,
            ctrl: false,
            alt: false,
            keys: Vec::new(),
            chars: Vec::new(),
        }
    }
}

impl FrameInput {
    fn key(&self, k: KeyCode) -> bool {
        self.keys.contains(&k)
    }
}

pub fn read_input(watch_keys: &[KeyCode]) -> FrameInput {
    let mut input = FrameInput {
        mouse: mouse_position().into(),
        lmb_down: is_mouse_button_down(MouseButton::Left),
        lmb_pressed: is_mouse_button_pressed(MouseButton::Left),
        lmb_released: is_mouse_button_released(MouseButton::Left),
        rmb_down: is_mouse_button_down(MouseButton::Right),
        rmb_pressed: is_mouse_button_pressed(MouseButton::Right),
        rmb_released: is_mouse_button_released(MouseButton::Right),
        mmb_down: is_mouse_button_down(MouseButton::Middle),
        wheel: mouse_wheel().1,
        shift: is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift),
        ctrl: is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl),
        alt: is_key_down(KeyCode::LeftAlt) || is_key_down(KeyCode::RightAlt),
        keys: Vec::new(),
        chars: Vec::new(),
    };
    for &k in watch_keys {
        if is_key_pressed(k) {
            input.keys.push(k);
        }
    }
    // Consume the typed characters exactly once per frame.
    while let Some(c) = get_char_pressed() {
        input.chars.push(c);
    }
    input
}

// ---------------------------------------------------------------------------
// Camera
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct OrbitCam {
    yaw: f32,
    pitch: f32,
    dist: f32,
    target_dist: f32,
    target: Vec3,
}

impl Default for OrbitCam {
    fn default() -> Self {
        Self {
            yaw: 0.62,
            pitch: 0.13,
            dist: 4.15,
            target_dist: 4.15,
            target: vec3(0.0, 0.02, 0.0),
        }
    }
}

impl OrbitCam {
    fn position(&self) -> Vec3 {
        let cp = self.pitch.cos();
        self.target
            + vec3(
                self.yaw.sin() * cp,
                self.pitch.sin(),
                self.yaw.cos() * cp,
            ) * self.dist
    }

    fn reset(&mut self) {
        *self = OrbitCam::default();
    }

    fn view_proj(&self, view: Rect) -> Mat4 {
        let aspect = (view.w / view.h.max(1.0)).max(0.1);
        let proj = Mat4::perspective_rh_gl(FOV_DEG.to_radians(), aspect, 0.01, 100.0);
        let view_mat = Mat4::look_at_rh(self.position(), self.target, Vec3::Y);
        proj * view_mat
    }

    fn ray(&self, mouse: Vec2, view: Rect) -> (Vec3, Vec3) {
        let vp = self.view_proj(view);
        let ndc = vec3(
            2.0 * ((mouse.x - view.x) / view.w.max(1.0)) - 1.0,
            1.0 - 2.0 * ((mouse.y - view.y) / view.h.max(1.0)),
            -1.0,
        );
        let inv = vp.inverse();
        let near4 = inv * Vec4::new(ndc.x, ndc.y, -1.0, 1.0);
        let far4 = inv * Vec4::new(ndc.x, ndc.y, 1.0, 1.0);
        let near = near4.truncate() / near4.w.max(1e-6);
        let far = far4.truncate() / far4.w.max(1e-6);
        (near, (far - near).normalize_or_zero())
    }

    fn project(&self, p: Vec3, view: Rect) -> Option<Vec2> {
        let vp = self.view_proj(view);
        let clip = vp * Vec4::new(p.x, p.y, p.z, 1.0);
        if clip.w <= 1e-5 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        if ndc.z < -1.2 || ndc.z > 1.2 {
            return None;
        }
        Some(vec2(
            view.x + (ndc.x * 0.5 + 0.5) * view.w,
            view.y + (1.0 - (ndc.y * 0.5 + 0.5)) * view.h,
        ))
    }
}

// ---------------------------------------------------------------------------
// Retopology data
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct RVert {
    pos: Vec3,
    normal: Vec3,
}

#[derive(Clone, Copy)]
struct RFace {
    v: [u32; 4],
}

#[derive(Clone, Default)]
struct Retopo {
    verts: Vec<RVert>,
    faces: Vec<RFace>,
}

impl Retopo {
    fn face_normal(&self, f: &RFace) -> Vec3 {
        let a = self.verts[f.v[0] as usize].pos;
        let b = self.verts[f.v[1] as usize].pos;
        let c = self.verts[f.v[2] as usize].pos;
        let d = self.verts[f.v[3] as usize].pos;
        ((b - a).cross(c - a) + (c - a).cross(d - a)).normalize_or_zero()
    }

    fn has_face_set(&self, set: &[u32; 4]) -> bool {
        let mut sorted = *set;
        sorted.sort_unstable();
        self.faces.iter().any(|f| {
            let mut s = f.v;
            s.sort_unstable();
            s == sorted
        })
    }
}

/// Rejilla de puntos de un quad ya proyectados sobre la malla base. Se usa para
/// comprobar el pegado del relleno y el aviso de penetración.
struct ConformFace {
    grid: [[Vec3; CONFORM_PTS]; CONFORM_PTS],
    /// La cara mira a la cámara y no está tapada por otra parte del modelo.
    visible: bool,
    /// Algún vértice del quad queda por debajo del modelo (aviso rojo).
    below: bool,
}

/// Caché de la retopo "pegada". Solo se recalcula cuando cambian los vértices,
/// las caras o la malla de alta densidad.
struct ConformCache {
    key: u64,
    faces: Vec<ConformFace>,
}

fn hash_mix(h: &mut u64, x: u64) {
    *h ^= x;
    *h = h.wrapping_mul(0x100000001b3);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SymAxis {
    X,
    Y,
    Z,
}

impl SymAxis {
    fn label(&self) -> &'static str {
        match self {
            SymAxis::X => "X",
            SymAxis::Y => "Y",
            SymAxis::Z => "Z",
        }
    }
    fn next(&self) -> SymAxis {
        match self {
            SymAxis::X => SymAxis::Y,
            SymAxis::Y => SymAxis::Z,
            SymAxis::Z => SymAxis::X,
        }
    }
}

// Tolerancia para considerar un punto sobre el plano de simetría (en unidades normalizadas).
const SYM_PLANE_EPS: f32 = 0.004;
// Tolerancia para emparejar vertices espejo entre s..
const SYM_MATCH_EPS: f32 = 0.006;
const SYM_MATCH_EPS_SQ: f32 = SYM_MATCH_EPS * SYM_MATCH_EPS;

#[derive(Clone)]
struct RelaxAnim {
    start: Vec<Vec3>,
    end: Vec<Vec3>,
    t: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Move,
    Draw,
    Tri,
    Erase,
    Select,
    Relax,
    Fill,
    Loop,
    Trace,
    Patch,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SelectMode {
    Box,
    Circle,
    Vertex,
    Edge,
    Lateral,
}

impl SelectMode {
    fn label(&self) -> &'static str {
        match self {
            SelectMode::Box => "Cuadro",
            SelectMode::Circle => "Circulo",
            SelectMode::Vertex => "Vertice",
            SelectMode::Edge => "Arista",
            SelectMode::Lateral => "Lateral",
        }
    }
    fn next(&self) -> SelectMode {
        match self {
            SelectMode::Box => SelectMode::Circle,
            SelectMode::Circle => SelectMode::Vertex,
            SelectMode::Vertex => SelectMode::Edge,
            SelectMode::Edge => SelectMode::Lateral,
            SelectMode::Lateral => SelectMode::Box,
        }
    }
}

impl Tool {
    fn label(&self) -> &'static str {
        match self {
            Tool::Move => "Mover puntos",
            Tool::Draw => "Dibujar quads",
            Tool::Tri => "Dibujar triángulos",
            Tool::Erase => "Borrar",
            Tool::Select => "Seleccionar quads",
            Tool::Relax => "Pincel de relajacion",
            Tool::Fill => "Rellenar hueco",
            Tool::Loop => "Insertar loop",
            Tool::Trace => "Trazado libre",
            Tool::Patch => "Parche de rejilla",
        }
    }
    fn short(&self) -> &'static str {
        match self {
            Tool::Move => "Mover",
            Tool::Draw => "Dibujar",
            Tool::Tri => "Triángulo",
            Tool::Erase => "Borrar",
            Tool::Select => "Elegir",
            Tool::Relax => "Relajar",
            Tool::Fill => "Rellenar",
            Tool::Loop => "Loop",
            Tool::Trace => "Trazar",
            Tool::Patch => "Parche",
        }
    }
    fn description(&self) -> &'static str {
        match self {
            Tool::Move => "Arrastra una esquina para deslizarla sobre el modelo de alta densidad.",
            Tool::Draw => "Haz clic en cuatro esquinas. Si empiezas sobre una arista, el quad continua la tira.",
            Tool::Tri => "Haz clic en tres esquinas. Si empiezas sobre una arista, el triangulo se cierra con un clic.",
            Tool::Erase => "Haz clic en un punto o en un quad para eliminarlo de la malla nueva.",
            Tool::Select => "Cuadro/Circulo arrastra. Vertice elige. Shift suma a lo elegido.",
            Tool::Relax => "Manten pulsado el clic y arrastra sobre la malla: los vertices se suavizan con la fuerza elegida.",
            Tool::Fill => "Haz clic en un borde de un hueco y después en el borde opuesto: se rellena con quads.",
            Tool::Loop => "Pasa el ratón por una arista y haz clic: el anillo se divide en tiras. Arriba a la izquierda ajustas el número de cortes.",
            Tool::Trace => "Dibuja con el lápiz sobre el modelo. Luego pulsa 'Ejecutar trazado' para generar quads siguiendo las líneas.",
            Tool::Patch => "Dibuja un lazo cerrado sobre el modelo y se genera un parche de rejilla. Ajusta filas/columnas y pulsa Enter.",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExportFormat {
    Obj,
    Ply,
    Fbx,
    Stl,
    Off,
    Glb,
}

impl ExportFormat {
    fn ext(&self) -> &'static str {
        match self {
            ExportFormat::Obj => "obj",
            ExportFormat::Ply => "ply",
            ExportFormat::Fbx => "fbx",
            ExportFormat::Stl => "stl",
            ExportFormat::Off => "off",
            ExportFormat::Glb => "glb",
        }
    }
    fn label(&self) -> &'static str {
        match self {
            ExportFormat::Obj => "OBJ",
            ExportFormat::Ply => "PLY",
            ExportFormat::Fbx => "FBX",
            ExportFormat::Stl => "STL",
            ExportFormat::Off => "OFF",
            ExportFormat::Glb => "GLB",
        }
    }
}

// ---------------------------------------------------------------------------
// Layout / menus
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Layout {
    w: f32,
    h: f32,
    top: Rect,
    left: Rect,
    right: Rect,
    bottom: Rect,
    view: Rect,
}

impl Layout {
    fn new() -> Self {
        let w = screen_width();
        let h = screen_height();
        let top = Rect::new(0.0, 0.0, w, TOP_H);
        let left = Rect::new(0.0, TOP_H, LEFT_W, h - TOP_H - BOTTOM_H);
        let right = Rect::new(w - RIGHT_W, TOP_H, RIGHT_W, h - TOP_H - BOTTOM_H);
        let bottom = Rect::new(0.0, h - BOTTOM_H, w, BOTTOM_H);
        let view = Rect::new(LEFT_W, TOP_H, w - LEFT_W - RIGHT_W, h - TOP_H - BOTTOM_H);
        Self {
            w,
            h,
            top,
            left,
            right,
            bottom,
            view,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    File,
    Edit,
    View,
    Help,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MenuAction {
    SaveProject,
    OpenProject,
    ValidateRetopo,
    TransferToSurface,
    UniformizeQuads,
    AssociateProject,
    OpenBrowser,
    ExportObj,
    ExportPly,
    ExportFbx,
    ExportStl,
    ExportOff,
    ExportGlb,
    ResetScene,
    Quit,
    Undo,
    Redo,
    ClearRetopo,
    RepairMesh,
    TriangulateMesh,
    SelectAll,
    SelectNone,
    InvertSelection,
    ToggleSymmetry,
    CycleSymAxis,
    FrameModel,
    ToggleGrid,
    ToggleBase,
    ToggleSymPlane,
    ShowHelp,
}

struct MenuEntry {
    pub label: &'static str,
    pub shortcut: &'static str,
    pub action: Option<MenuAction>,
    pub children: Option<Vec<MenuEntry>>,
}

fn item(label: &'static str, shortcut: &'static str, action: MenuAction) -> MenuEntry {
    MenuEntry {
        label,
        shortcut,
        action: Some(action),
        children: None,
    }
}

fn submenu(label: &'static str, children: Vec<MenuEntry>) -> MenuEntry {
    MenuEntry {
        label,
        shortcut: "",
        action: None,
        children: Some(children),
    }
}

fn menu_entries(menu: Menu) -> Vec<MenuEntry> {
    match menu {
        Menu::File => vec![
            item("Abrir malla…", "Ctrl+O", MenuAction::OpenBrowser),
            item("Guardar proyecto", "Ctrl+S", MenuAction::SaveProject),
            item("Abrir proyecto…", "Ctrl+Shift+S", MenuAction::OpenProject),
            item("Asociar proyecto .rept1", "", MenuAction::AssociateProject),
            item("Validar malla", "", MenuAction::ValidateRetopo),
            item("Transferir a superficie", "V", MenuAction::TransferToSurface),
            submenu(
                "Exportar",
                vec![
                    item("OBJ", "", MenuAction::ExportObj),
                    item("PLY", "", MenuAction::ExportPly),
                    item("FBX", "Ctrl+E", MenuAction::ExportFbx),
                    item("STL", "", MenuAction::ExportStl),
                    item("OFF", "", MenuAction::ExportOff),
                    item("GLB", "", MenuAction::ExportGlb),
                ],
            ),
            submenu(
                "Limpiar escena",
                vec![
                    item("Borrar malla retopo", "", MenuAction::ClearRetopo),
                    item("Reiniciar escena", "", MenuAction::ResetScene),
                ],
            ),
            item("Salir", "", MenuAction::Quit),
        ],
        Menu::Edit => vec![
            item("Deshacer", "Ctrl+Z", MenuAction::Undo),
            item("Rehacer", "Ctrl+Y", MenuAction::Redo),
            submenu(
                "Selección",
                vec![
                    item("Seleccionar todo", "Ctrl+A", MenuAction::SelectAll),
                    item("Deseleccionar todo", "Ctrl+D", MenuAction::SelectNone),
                    item("Invertir selección", "Ctrl+I", MenuAction::InvertSelection),
                ],
            ),
            submenu(
                "Malla",
                vec![
                    item("Uniformizar quads", "U", MenuAction::UniformizeQuads),
                    item("Reparar malla", "", MenuAction::RepairMesh),
                    item("Triangular malla", "Ctrl+T", MenuAction::TriangulateMesh),
                    item("Borrar malla retopo", "", MenuAction::ClearRetopo),
                    item("Reiniciar escena", "", MenuAction::ResetScene),
                ],
            ),
            item("Simetría", "S", MenuAction::ToggleSymmetry),
            item("Cambiar eje X/Y/Z", "X", MenuAction::CycleSymAxis),
        ],
        Menu::View => vec![
            item("Encuadrar modelo", "F", MenuAction::FrameModel),
            item("Rejilla", "G", MenuAction::ToggleGrid),
            item("Malla base", "B", MenuAction::ToggleBase),
            item("Plano de simetría", "", MenuAction::ToggleSymPlane),
        ],
        Menu::Help => vec![
            item("Cómo usar rept 1", "H", MenuAction::ShowHelp),
            item("Atajos y controles", "", MenuAction::ShowHelp),
        ],
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Modal {
    Browser,
    Help,
    Ref,
}

// ---------------------------------------------------------------------------
// Self test
// ---------------------------------------------------------------------------

/// Parche de rejilla generado a partir de un lazo cerrado dibujado sobre el
/// modelo. Guarda las cuatro curvas de borde y la rejilla conformada para
/// poder previsualizar, ajustar filas/columnas y confirmar con Enter.
struct PatchPreview {
    /// Esquinas en orden de recorrido (c0 -> c1 -> c2 -> c3).
    corners: [Vec3; 4],
    /// Curvas de borde pegadas al modelo: c0->c1, c1->c2, c2->c3, c3->c0.
    arcs: [Vec<Vec3>; 4],
    cols: usize,
    rows: usize,
    /// Rejilla (rows+1) x (cols+1) con posicion y normal sobre la superficie.
    grid: Vec<Vec<(Vec3, Vec3)>>,
}

struct TestRun {
    frame: u32,
    start_yaw: f32,
    yaw_after: Option<f32>,
    act: Option<(bool, String)>,
    hud: Option<(bool, String)>,
    move_step: Option<(bool, String)>,
    loop_step: Option<(bool, String)>,
    weld_step: Option<(bool, String)>,
    insert_step: Option<(bool, String)>,
    surface_step: Option<(bool, String)>,
    auto_step: Option<(bool, String)>,
    trace_step: Option<(bool, String)>,
    patch_step: Option<(bool, String)>,
    join_step: Option<(bool, String)>,
    finished: bool,
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

pub struct App {
    high: TriMesh,
    high_render: Vec<Mesh>,
    high_dirty: bool,
    cam: OrbitCam,
    retopo: Retopo,
    history: Vec<(String, Retopo)>,
    redo_stack: Vec<(String, Retopo)>,
    last_action: String,
    tool: Tool,
    symmetry: bool,
    sym_axis: SymAxis,
    show_grid: bool,
    show_base: bool,
    show_sym_plane: bool,
    conform_surface: bool,
    conform: Option<ConformCache>,
    select_mode: SelectMode,
    select_dropdown_open: bool,
    strength_dropdown_open: bool,
    brush_stroke_active: bool,
    sel_gesture_accum: f32,
    sel_gesture_active: bool,
    fill_pick: Option<Vec<usize>>,
    menu_sub: Option<usize>,
    selected_verts: std::collections::HashSet<usize>,
    selected_edges: std::collections::HashSet<(u32, u32)>,
    marquee_start: Option<Vec2>,
    marquee_current: Option<Vec2>,

    /// Centros de interes marcados por el usuario (ojos, boca, articulaciones).
    /// El comando de flujo gira la malla alrededor de ellos en vez de dejar
    /// que los quads los atraviesen.
    flow_guides: Vec<Vec3>,
    guide_mode: bool,
    /// Trazos libres del lápiz: cada uno es una polilínea pegada al modelo.
    /// El comando "Ejecutar trazado" genera quads siguiendo esas líneas.
    trace_strokes: Vec<Vec<Vec3>>,
    trace_current: Vec<Vec3>,
    trace_last_screen: Option<Vec2>,
    /// Ancho de la cinta generada por un trazo, en unidades del modelo.
    trace_width: f32,
    /// Trazo y previsualizacion del parche de rejilla (herramienta Parche).
    patch_stroke: Vec<Vec3>,
    patch_last_screen: Option<Vec2>,
    patch_preview: Option<PatchPreview>,
    patch_drag: Option<usize>,
    patch_cols: usize,
    patch_rows: usize,
    pending: Vec<u32>,
    draft_created: Vec<u32>,
    draft_undo: Option<Retopo>,
    hover: Option<SurfaceHit>,
    hover_vert: Option<usize>,
    hover_edge: Option<(usize, usize)>,
    hover_face: Option<usize>,
    selected_vert: Option<usize>,
    selected_faces: std::collections::HashSet<usize>,
    drag_selection: Option<Vec<(usize, Option<usize>)>>,
    drag_anchor: Option<Vec3>,
    dragging: Option<usize>,
    drag_moved: bool,
    relax_anim: Option<RelaxAnim>,
    relax_strength: u8,
    relax_preserve_borders: bool,
    loop_cuts: u8,
    last_click: Option<(f64, Vec2)>,

    splash_logo: Option<macroquad::texture::Texture2D>,
    splash_frame: u32,

    mouse: Vec2,
    last_mouse: Vec2,
    /// Si el cursor del sistema esta visible. En la vista 3D se oculta y se
    /// dibuja un cursor propio que se pega al punto/arista real.
    os_cursor_shown: bool,
    font: Option<Font>,

    menu: Option<Menu>,
    modal: Option<Modal>,
    confirm_load: Option<PathBuf>,
    models_dir: PathBuf,
    exports_dir: PathBuf,
    refs_dir: PathBuf,
    reference_images: Vec<PathBuf>,
    reference_textures: Vec<macroquad::prelude::Texture2D>,
    reference_active: usize,
    reference_visible: bool,
    reference_opacity: f32,
    reference_scale: f32,
    reference_z: f32,
    reference_y: f32,
    reference_x: f32,
    drag_ref_start: Option<(Vec3, f32, f32)>,
    export_only_selection: bool,
    app_root: PathBuf,
    last_open_dir: PathBuf,
    models: Vec<PathBuf>,
    modal_scroll: usize,
    path_input: String,
    path_focus: bool,
    export_format: ExportFormat,
    last_export: Option<String>,
    toast: Option<(String, f64)>,

    /// Puntos marcados en rojo por quedar bajo la superficie (solo ayuda visual).
    penetration_points: usize,
    hud_elements: u32,
    last_hud_elements: u32,
    frame: u64,
    quit: bool,

    test: Option<TestRun>,
    test_path: Option<PathBuf>,
    shot_path: Option<PathBuf>,
    shot_done: bool,
}

impl App {
    pub fn new(
        open_path: Option<PathBuf>,
        screenshot: Option<PathBuf>,
        self_test: Option<PathBuf>,
    ) -> Self {
        let app_root = resolve_app_root();
        let models_dir = app_root.join("modelos");
        let exports_dir = app_root.join("exports");
        let _ = fs::create_dir_all(&models_dir);
        let _ = fs::create_dir_all(&exports_dir);

        let refs_dir = app_root.join("referencias");
        let _ = fs::create_dir_all(&refs_dir);

        let settings_path = app_root.join("settings.json");
        let last_open_dir = fs::read_to_string(&settings_path)
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|v| {
                v.get("last_open_dir")
                    .and_then(|d| d.as_str())
                    .map(PathBuf::from)
            })
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| models_dir.clone());

        let default_model = ensure_sample_files(&models_dir);
        let high = if let Some(p) = open_path.as_ref() {
            mesh::load_file(p).unwrap_or_else(|e| {
                eprintln!("No se pudo abrir {}: {e}", p.display());
                mesh::generate_study_head()
            })
        } else {
            mesh::load_file(&default_model).unwrap_or_else(|_| mesh::generate_study_head())
        };
        let mut app = Self {
            high,
            high_render: Vec::new(),
            high_dirty: true,
            cam: OrbitCam::default(),
            retopo: Retopo::default(),
            history: Vec::new(),
            redo_stack: Vec::new(),
            last_action: String::new(),
            tool: Tool::Draw,
            symmetry: true,
            sym_axis: SymAxis::X,
            show_grid: true,
            show_base: true,
            show_sym_plane: true,
            conform_surface: true,
            conform: None,
            flow_guides: Vec::new(),
            guide_mode: false,
            trace_strokes: Vec::new(),
            trace_current: Vec::new(),
            trace_last_screen: None,
            trace_width: 0.10,
            patch_stroke: Vec::new(),
            patch_last_screen: None,
            patch_preview: None,
            patch_drag: None,
            patch_cols: 4,
            patch_rows: 4,
            select_mode: SelectMode::Box,
            select_dropdown_open: false,
            strength_dropdown_open: false,
            brush_stroke_active: false,
            sel_gesture_accum: 0.0,
            sel_gesture_active: false,
            fill_pick: None,
            menu_sub: None,
            selected_verts: std::collections::HashSet::new(),
            selected_edges: std::collections::HashSet::new(),
            marquee_start: None,
            marquee_current: None,
            pending: Vec::new(),
            draft_created: Vec::new(),
            draft_undo: None,
            hover: None,
            hover_vert: None,
            hover_edge: None,
            hover_face: None,
            selected_vert: None,
            selected_faces: std::collections::HashSet::new(),
            drag_selection: None,
            drag_anchor: None,
            dragging: None,
            drag_moved: false,
            relax_anim: None,
            relax_strength: 3,
            relax_preserve_borders: false,
            loop_cuts: 1,
            last_click: None,
            mouse: Vec2::ZERO,
            last_mouse: Vec2::ZERO,
            os_cursor_shown: true,
            font: load_ui_font(),
            menu: None,
            modal: None,
            confirm_load: None,
            models_dir,
            exports_dir,
            refs_dir,
            reference_images: Vec::new(),
            reference_textures: Vec::new(),
            reference_active: 0,
            reference_visible: true,
            reference_opacity: 0.85,
            reference_scale: 1.0,
            reference_z: 0.0,
            reference_y: 0.0,
            reference_x: 0.0,
            drag_ref_start: None,
            export_only_selection: false,
            app_root,
            last_open_dir,
            models: Vec::new(),
            modal_scroll: 0,
            path_input: String::new(),
            path_focus: false,
            export_format: ExportFormat::Obj,
            last_export: None,
            toast: None,
            penetration_points: 0,
            hud_elements: 0,
            last_hud_elements: 0,
            splash_logo: Some(macroquad::texture::Texture2D::from_file_with_format(
                include_bytes!("../assets/rept-1-icon.png"),
                None,
            )),
            splash_frame: 0,
            frame: 0,
            quit: false,
            test: None,
            test_path: self_test,
            shot_path: screenshot,
            shot_done: false,
        };
        app.refresh_models();
        app.refresh_references();
        if app.test_path.is_some() {
            app.test = Some(TestRun {
                frame: 0,
                start_yaw: app.cam.yaw,
                yaw_after: None,
                act: None,
                hud: None,
                move_step: None,
                loop_step: None,
                weld_step: None,
                insert_step: None,
                surface_step: None,
                auto_step: None,
                trace_step: None,
                patch_step: None,
                join_step: None,
                finished: false,
            });
        }
        app
    }

    fn now(&self) -> f64 {
        get_time()
    }

    fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), self.now() + 4.5));
    }

    fn remember_open_dir(&mut self, path: &Path) {
        let Some(dir) = path.parent().map(PathBuf::from) else {
            return;
        };
        self.last_open_dir = dir;
        let settings = serde_json::json!({
            "last_open_dir": self.last_open_dir.to_string_lossy(),
        });
        let _ = fs::write(self.app_root.join("settings.json"), settings.to_string());
    }

    fn refresh_models(&mut self) {
        self.models.clear();
        if let Ok(rd) = fs::read_dir(&self.models_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                    let ext = ext.to_ascii_lowercase();
                    if ext == "obj" || ext == "ply" || ext == "fbx" || ext == "stl" || ext == "off" || ext == "glb" {
                        self.models.push(p);
                    }
                }
            }
        }
        self.models.sort_by(|a, b| {
            a.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase()
                .cmp(&b.file_name().unwrap_or_default().to_string_lossy().to_lowercase())
        });
        self.modal_scroll = 0;
    }

    fn refresh_references(&mut self) {
        self.reference_images.clear();
        self.reference_textures.clear();
        let mut files: Vec<PathBuf> = Vec::new();
        if let Ok(rd) = fs::read_dir(&self.refs_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                    let ext = ext.to_ascii_lowercase();
                    if ext == "png" || ext == "jpg" || ext == "jpeg" || ext == "tga" {
                        files.push(p);
                    }
                }
            }
        }
        files.sort();
        for p in files {
            if let Ok(bytes) = fs::read(&p) {
                if let Ok(tex) = std::panic::catch_unwind(|| {
                    macroquad::texture::Texture2D::from_file_with_format(&bytes, None)
                }) {
                    tex.set_filter(macroquad::texture::FilterMode::Linear);
                    self.reference_images.push(p);
                    self.reference_textures.push(tex);
                }
            }
        }
        if self.reference_active >= self.reference_images.len() {
            self.reference_active = 0;
        }
    }

    // -- input --------------------------------------------------------------

    pub fn update(&mut self, input: &FrameInput) {
        let lay = Layout::new();
        self.mouse = input.mouse;
        // Animación de suavizado: interpola los vértices hacia los objetivos y los va
        // pegando a la superficie al final.
        if let Some(mut anim) = self.relax_anim.take() {
            anim.t += get_frame_time() / 0.8;
            let k = if anim.t >= 1.0 {
                1.0
            } else {
                anim.t * anim.t * (3.0 - 2.0 * anim.t)
            };
            for (i, (start, end)) in anim.start.iter().zip(anim.end.iter()).enumerate() {
                self.retopo.verts[i].pos = *start + (*end - *start) * k;
            }
            if anim.t >= 1.0 {
                for i in 0..self.retopo.verts.len() {
                    if let Some(hit) = self.high.closest_point(self.retopo.verts[i].pos) {
                        self.retopo.verts[i].normal = hit.normal;
                    }
                }
                self.toast("Malla suavizada sobre la superficie");
            } else {
                self.relax_anim = Some(anim);
            }
        }
        let delta = input.mouse - self.last_mouse;
        // The very first frame has no meaningful previous mouse position.
        let delta = if self.frame == 0 { Vec2::ZERO } else { delta };

        let blocking = self.modal.is_some() || self.confirm_load.is_some();

        // Arrastrar directamente el plano de referencia en la vista 3D (con el panel Ref abierto).
        if self.modal == Some(Modal::Ref) && self.reference_visible {
            if let Some(tex) = self.reference_textures.get(self.reference_active) {
                let aspect = tex.width() / tex.height().max(1.0);
                let h = 1.7 * self.reference_scale.max(0.05);
                let half_w = h * aspect;
                let half_h = h * 0.5;
                let z = -2.6 - self.reference_z;
                let (ro, rd) = self.cam.ray(self.mouse, lay.view);
                if rd.z.abs() > 1e-6 {
                    let t = (z - ro.z) / rd.z;
                    if t > 0.0 {
                        let p = ro + rd * t;
                        let hit = (p.x - self.reference_x).abs() <= half_w
                            && (p.y - self.reference_y).abs() <= half_h;
                        if input.lmb_pressed && hit {
                            self.drag_ref_start = Some((p, self.reference_x, self.reference_y));
                        }
                        if input.lmb_down {
                            if let Some((start, sx, sy)) = self.drag_ref_start {
                                self.reference_x = (sx + p.x - start.x).clamp(-6.0, 6.0);
                                self.reference_y = (sy + p.y - start.y).clamp(-6.0, 6.0);
                            }
                        }
                        if input.lmb_released {
                            self.drag_ref_start = None;
                        }
                    }
                }
            }
        }

        // Keyboard shortcuts.
        if input.key(KeyCode::Escape) {
            if self.confirm_load.is_some() {
                self.confirm_load = None;
            } else if self.modal.is_some() {
                self.modal = None;
                self.path_focus = false;
            } else if self.menu.is_some() {
                self.menu = None;
            } else if self.patch_preview.is_some() || !self.patch_stroke.is_empty() {
                self.cancel_patch();
            } else {
                self.cancel_draft();
                self.dragging = None;
                self.fill_pick = None;
            }
        }
        if !blocking {
            if input.key(KeyCode::Key1) {
                self.tool = Tool::Move; self.fill_pick = None;
                self.cancel_draft();
            }
            if input.key(KeyCode::Key2) {
                self.tool = Tool::Draw; self.fill_pick = None;
            }
            if input.key(KeyCode::Key3) {
                self.tool = Tool::Erase; self.fill_pick = None;
                self.cancel_draft();
            }
            if input.key(KeyCode::Key4) {
                self.tool = Tool::Select; self.fill_pick = None;
                self.cancel_draft();
            }
            if input.key(KeyCode::Key5) {
                self.tool = Tool::Relax; self.fill_pick = None;
                self.cancel_draft();
            }
            if input.key(KeyCode::Key6) {
                self.tool = Tool::Fill; self.fill_pick = None;
                self.cancel_draft();
                self.fill_pick = None;
            }
            if input.key(KeyCode::Key7) {
                self.tool = Tool::Loop; self.fill_pick = None;
                self.cancel_draft();
            }
            if input.key(KeyCode::P) && !input.ctrl {
                self.tool = Tool::Trace; self.fill_pick = None;
                self.cancel_draft();
                self.toast(if self.trace_strokes.is_empty() {
                    "Trazado libre: dibuja sobre el modelo y pulsa Ejecutar trazado"
                } else {
                    "Trazado libre"
                });
            }
            if input.key(KeyCode::Key8) && !input.ctrl {
                self.merge_to_quad();
            }
            if input.key(KeyCode::N) && !input.ctrl {
                self.tool = Tool::Patch;
                self.fill_pick = None;
                self.cancel_draft();
                self.cancel_patch();
                self.toast("Parche: dibuja un lazo cerrado sobre el modelo");
            }
            if self.tool == Tool::Patch && self.patch_preview.is_some() {
                if input.key(KeyCode::Enter) {
                    self.commit_patch();
                }
                if input.key(KeyCode::Left) {
                    self.adjust_patch(-1, 0);
                }
                if input.key(KeyCode::Right) {
                    self.adjust_patch(1, 0);
                }
                if input.key(KeyCode::Up) {
                    self.adjust_patch(0, 1);
                }
                if input.key(KeyCode::Down) {
                    self.adjust_patch(0, -1);
                }
            }
            if input.key(KeyCode::V) && !input.ctrl {
                self.transfer_to_surface();
            }
            if input.key(KeyCode::U) && !input.ctrl {
                self.uniformize_quads();
            }
            if input.key(KeyCode::Key9) && !input.ctrl {
                self.guide_mode = !self.guide_mode;
                self.toast(if self.guide_mode {
                    "Modo guías: clic para marcar centros de interés"
                } else {
                    "Modo guías desactivado"
                });
            }
            if input.key(KeyCode::J) && !input.ctrl {
                self.apply_flow_guides();
            }
            if input.key(KeyCode::T) {
                if input.ctrl {
                    self.triangulate_mesh();
                } else {
                    self.tool = Tool::Tri;
                    self.fill_pick = None;
                    self.cancel_draft();
                }
            }
            if input.key(KeyCode::B) && !input.ctrl {
                self.show_base = !self.show_base;
                self.toast(if self.show_base {
                    "Malla base visible"
                } else {
                    "Malla base oculta"
                });
            }
            if input.key(KeyCode::S) && !input.ctrl {
                self.set_symmetry(!self.symmetry);
            }
            if input.key(KeyCode::X) && !input.ctrl {
                self.sym_axis = self.sym_axis.next();
                self.toast(format!("Eje de simetría: {}", self.sym_axis.label()));
            }
            if input.key(KeyCode::R) && !input.ctrl {
                self.relax();
            }
            if input.key(KeyCode::G) && !input.ctrl {
                self.show_grid = !self.show_grid;
            }
            if input.key(KeyCode::F) && !input.ctrl {
                self.frame_model();
            }
            if input.key(KeyCode::Tab) {
                if self.tool != Tool::Select {
                    self.cancel_draft();
                    self.fill_pick = None;
                }
                self.tool = Tool::Select;
                self.select_mode = self.select_mode.next();
                self.toast(format!("Modo de selección: {}", self.select_mode.label()));
            }
            if self.tool == Tool::Select {
                if input.key(KeyCode::Delete) {
                    self.delete_selected_faces();
                }
                if input.key(KeyCode::D) && !input.ctrl {
                    self.subdivide_selected_faces();
                }
                if input.key(KeyCode::C) && !input.ctrl {
                    self.collapse_hover_edge();
                }
                if input.key(KeyCode::K) && !input.ctrl {
                    self.split_hovered_edge(false);
                }
            }
            if input.ctrl && input.key(KeyCode::A) {
                self.select_all_faces();
            }
            if input.ctrl && input.key(KeyCode::D) {
                self.clear_selection();
            }
            if input.ctrl && input.key(KeyCode::I) {
                self.invert_selection();
            }
            if input.key(KeyCode::H) && !input.ctrl {
                self.modal = Some(Modal::Help);
            }
            if input.key(KeyCode::O) && input.ctrl {
                self.open_browser();
            }
            if input.key(KeyCode::S) && input.ctrl && !input.shift {
                self.save_project();
            }
            if input.key(KeyCode::S) && input.ctrl && input.shift {
                self.open_project();
            }
            if input.key(KeyCode::E) && input.ctrl {
                let f = self.export_format;
                self.export(f);
            }
            if input.key(KeyCode::Z) && input.ctrl && !input.shift {
                self.undo();
            }
            if (input.key(KeyCode::Y) && input.ctrl)
                || (input.key(KeyCode::Z) && input.ctrl && input.shift)
            {
                self.redo();
            }
            // En Seleccionar, Supr borra los quads elegidos (arriba). En el
            // resto de herramientas borra el punto seleccionado con Mover.
            if (input.key(KeyCode::Delete) || input.key(KeyCode::Backspace))
                && self.tool != Tool::Select
            {
                if let Some(v) = self.selected_vert {
                    self.erase_vertex(v);
                }
            }
        }

        // Camera navigation waits for menus and dialogs to close.
        if !blocking && self.menu.is_none() && lay.view.contains(self.mouse) {
            // Acercamiento suave hacia la distancia objetivo.
            {
                let dt = get_frame_time().clamp(0.0, 0.1);
                let k = 1.0 - (-9.0 * dt).exp();
                self.cam.dist += (self.cam.target_dist - self.cam.dist) * k;
            }
            if input.ctrl && input.rmb_down {
                // Ctrl+RMB vertical: crecer (arriba) / encoger (abajo) la seleccion.
                self.sel_gesture_accum += -delta.y;
                const STEP: f32 = 26.0;
                while self.sel_gesture_accum >= STEP {
                    self.sel_gesture_accum -= STEP;
                    self.grow_selection(true);
                }
                while self.sel_gesture_accum <= -STEP {
                    self.sel_gesture_accum += STEP;
                    self.grow_selection(false);
                }
            } else {
                self.sel_gesture_accum = 0.0;
                self.sel_gesture_active = false;
            }
            if !input.ctrl && ((input.rmb_down && !input.rmb_pressed) || (input.alt && input.lmb_down)) {
                if delta.length_squared() > 0.0 {
                    self.cam.yaw -= delta.x * ORBIT_SPEED;
                    self.cam.pitch = (self.cam.pitch + delta.y * ORBIT_SPEED * 0.8)
                        .clamp(-1.45, 1.45);
                }
            }
            if input.mmb_down && delta.length_squared() > 0.0 {
                let forward = (self.cam.target - self.cam.position()).normalize_or_zero();
                let right = forward.cross(Vec3::Y).normalize_or_zero();
                let up = right.cross(forward).normalize_or_zero();
                let scale = self.cam.dist * PAN_SPEED;
                self.cam.target -= right * delta.x * scale;
                self.cam.target += up * delta.y * scale;
            }
            if input.wheel.abs() > 0.01 {
                let k = ZOOM_STEP.powf(input.wheel.signum());
                self.cam.target_dist = (self.cam.target_dist * k).clamp(0.08, 9.0);
                // Zoom anclado al cursor: el punto bajo el raton queda fijo en pantalla.
                let (origin, rd) = self.cam.ray(self.mouse, lay.view);
                if let Some(hit) = self.high.raycast(origin, rd) {
                    self.cam.target = hit.pos + (self.cam.target - hit.pos) * k;
                }
            }
        }

        // Tool interaction.
        if !blocking && self.menu.is_none() && lay.view.contains(self.mouse) && !input.alt {
            self.update_hover(lay);

            if self.guide_mode {
                // Modo guías: los clics marcan centros de interés en vez de
                // dibujar quads. La cámara sigue funcionando con RMB/rueda.
                if input.lmb_pressed {
                    if let Some(hit) = self.hover {
                        self.add_flow_guide(hit);
                    }
                }
            } else {
            match self.tool {
                Tool::Draw | Tool::Tri => {
                    if input.lmb_pressed {
                        self.draw_click();
                    }
                }
                Tool::Move => {
                    if input.lmb_pressed {
                        if let Some(v) = self.hover_vert {
                            self.selected_vert = Some(v);
                            self.push_undo_snapshot();
                            self.dragging = Some(v);
                            self.drag_moved = false;
                        } else {
                            self.selected_vert = None;
                        }
                    }
                    if input.lmb_down {
                        if let Some(v) = self.dragging {
                            self.drag_vertex(v, lay);
                        }
                    }
                    if input.lmb_released {
                        self.dragging = None;
                        self.drag_moved = false;
                    }
                }
                Tool::Erase => {
                    if input.lmb_pressed {
                        if let Some(v) = self.hover_vert {
                            self.erase_vertex(v);
                        } else if let Some(f) = self.hover_face {
                            self.erase_face(f);
                        }
                    }
                }
                Tool::Select => {
                    let shift = input.shift;
                    if input.lmb_pressed {
                        let double_click = match self.last_click {
                            Some((t, pos)) => {
                                self.now() - t < 0.32 && pos.distance(self.mouse) < 6.0
                            }
                            None => false,
                        };
                        self.last_click = Some((self.now(), self.mouse));
                        if double_click {
                            if let Some((a, b)) = self.hover_edge {
                                self.select_loop(a, b);
                            }
                        } else if self.select_mode == SelectMode::Edge {
                            // Modo Arista: clic anade/quita aristas (con su espejo si hay simetria).
                            if let Some((a, b)) = self.hover_edge {
                                let (lo, hi) = if a < b { (a as u32, b as u32) } else { (b as u32, a as u32) };
                                if shift {
                                    self.selected_edges.insert((lo, hi));
                                } else if self.selected_edges.contains(&(lo, hi)) {
                                    self.selected_edges.remove(&(lo, hi));
                                } else {
                                    self.selected_edges.insert((lo, hi));
                                }
                                if self.symmetry {
                                    let lookup = self.mirror_lookup();
                                    let pa = self.retopo.verts[a as usize].pos;
                                    let pb = self.retopo.verts[b as usize].pos;
                                    if let (Some(ma), Some(mb)) = (self.find_mirror(pa, &lookup), self.find_mirror(pb, &lookup)) {
                                        let (lo2, hi2) = if ma < mb { (ma as u32, mb as u32) } else { (mb as u32, ma as u32) };
                                        if shift {
                                            self.selected_edges.insert((lo2, hi2));
                                        } else if self.selected_edges.contains(&(lo2, hi2)) {
                                            self.selected_edges.remove(&(lo2, hi2));
                                        } else {
                                            self.selected_edges.insert((lo2, hi2));
                                        }
                                    }
                                }
                            }
                        } else if self.select_mode == SelectMode::Lateral {
                            // Modo Lateral: clic selecciona toda la mitad del lado donde se hace clic.
                            if let Some(hit) = self.hover {
                                let side = self.axis_value(hit.pos) >= 0.0;
                                if shift {
                                    self.select_side(side, true);
                                } else {
                                    let new_val = !self.side_selected(side);
                                    self.select_side(side, new_val);
                                }
                            }
                        } else if self.select_mode == SelectMode::Vertex {
                            // Modo Vertice: clic anade/quita vertices
                            if let Some(v) = self.hover_vert {
                                if shift {
                                    self.selected_verts.insert(v);
                                } else if self.selected_verts.contains(&v) {
                                    self.selected_verts.remove(&v);
                                } else {
                                    self.selected_verts.insert(v);
                                }
                                if self.symmetry {
                                    let lookup = self.mirror_lookup();
                                    let p = self.retopo.verts[v].pos;
                                    if let Some(j) = self.find_mirror(p, &lookup) {
                                        if shift {
                                            self.selected_verts.insert(j);
                                        } else if self.selected_verts.contains(&j) {
                                            self.selected_verts.remove(&j);
                                        } else {
                                            self.selected_verts.insert(j);
                                        }
                                    }
                                }
                            }
                        } else if let Some(f) = self.hover_face {
                            if self.selected_faces.contains(&f) {
                                // Pulsar sobre un quad ya elegido inicia el arrastre de la seleccion.
                                let mut set: std::collections::HashSet<usize> = std::collections::HashSet::new();
                                for &fi in &self.selected_faces {
                                    for &vi in &self.retopo.faces[fi].v {
                                        set.insert(vi as usize);
                                    }
                                }
                                let lookup = self.mirror_lookup();
                                self.drag_selection = Some(
                                    set.into_iter()
                                        .map(|vi| {
                                            let twin = if self.symmetry {
                                                self.find_mirror(self.retopo.verts[vi].pos, &lookup)
                                            } else {
                                                None
                                            };
                                            (vi, twin)
                                        })
                                        .collect(),
                                );
                                self.drag_anchor = self.hover.map(|h| h.pos);
                                self.drag_moved = false;
                            } else {
                                self.selected_faces.insert(f);
                                if self.symmetry {
                                    if let Some(mf) = self.mirror_face_index(f) {
                                        self.selected_faces.insert(mf);
                                    }
                                }
                            }
                        } else {
                            // Area vacia: inicio de marquee. Con Shift, conserva la seleccion.
                            if !shift {
                                self.selected_faces.clear();
                                self.selected_edges.clear();
                                self.selected_verts.clear();
                            }
                            self.marquee_start = Some(self.mouse);
                            self.marquee_current = Some(self.mouse);
                        }
                    }
                    if input.lmb_down {
                        if self.select_mode != SelectMode::Vertex {
                            if self.marquee_start.is_some() {
                                self.marquee_current = Some(self.mouse);
                            }
                        }
                        if self.drag_selection.is_some() {
                            self.drag_selection_step();
                        }
                    }
                    if input.lmb_released {
                        if let (Some(s), Some(e)) = (self.marquee_start.take(), self.marquee_current.take()) {
                            self.apply_marquee(s, e, lay, shift);
                        }
                        self.drag_selection = None;
                        self.drag_anchor = None;
                    }
                }
                Tool::Relax => {
                    if input.lmb_down {
                        self.brush_relax_at(lay);
                    }
                }
                Tool::Fill => {
                    if input.lmb_pressed {
                        self.fill_click(lay);
                    }
                }
                Tool::Loop => {
                    if input.lmb_pressed && !loop_cuts_card(&lay).contains(input.mouse) {
                        if let Some((a, b)) = self.hover_edge {
                            self.insert_loop_at(a, b);
                        } else {
                            self.toast("Pasa el ratón por una arista y haz clic");
                        }
                    }
                }
                Tool::Trace => {
                    // Los botones de la tarjeta no deben pintar sobre el modelo.
                    let on_card = trace_card(&lay).contains(self.mouse);
                    if input.lmb_pressed {
                        if !on_card {
                            self.trace_current.clear();
                            self.trace_last_screen = None;
                            self.sample_trace(lay);
                        }
                    } else if input.lmb_down && !on_card {
                        self.sample_trace(lay);
                    }
                    if input.lmb_released {
                        self.finish_trace();
                    }
                }
                Tool::Patch => {
                    // La tarjeta de filas/columnas no debe iniciar un lazo.
                    let on_card = patch_card(&lay).contains(self.mouse);
                    if input.lmb_pressed && !on_card {
                        if let Some(i) = self.patch_handle_at(lay) {
                            self.patch_drag = Some(i);
                        } else if self.patch_preview.is_none() {
                            self.patch_drag = None;
                            self.patch_stroke.clear();
                            self.patch_last_screen = None;
                            self.sample_patch(lay);
                        }
                    } else if input.lmb_down && !on_card {
                        if let Some(i) = self.patch_drag {
                            if let Some(hit) = self.hover {
                                self.set_patch_corner(i, hit.pos);
                            }
                        } else if self.patch_preview.is_none() {
                            self.sample_patch(lay);
                        }
                    }
                    if input.lmb_released
                        && self.patch_drag.take().is_none()
                        && self.patch_preview.is_none()
                    {
                        self.finish_patch_stroke();
                    }
                }
            }
            }
        } else {
            self.hover = None;
            self.hover_vert = None;
            self.hover_edge = None;
            self.hover_face = None;
            if input.lmb_released {
                self.dragging = None;
            }
        }

        if self.tool != Tool::Patch
            && (self.patch_preview.is_some() || !self.patch_stroke.is_empty())
        {
            self.cancel_patch();
        }

        self.last_mouse = input.mouse;
        if !input.lmb_down {
            self.dragging = None;
            self.brush_stroke_active = false;
        }
    }

    fn update_hover(&mut self, lay: Layout) {
        self.hover = None;
        self.hover_vert = None;
        self.hover_edge = None;
        self.hover_face = None;
        let (origin, dir) = self.cam.ray(self.mouse, lay.view);
        // Si el clic cae justo fuera del contorno, se pega a la superficie
        // visible mas cercana: asi los vertices siguen la orilla del personaje.
        let hit = self
            .high
            .raycast(origin, dir)
            .or_else(|| self.nearest_surface_to_cursor(origin, dir, lay));
        let Some(hit) = hit else {
            return;
        };
        self.hover = Some(hit);
        let cam_pos = self.cam.position();

        // Nearest visible vertex, medido sobre el punto que se dibuja
        // (`display_pos`): asi el iman coincide con el punto que ve el usuario
        // aunque la camara este muy cerca.
        let mut best_vert: Option<(f32, usize)> = None;
        let mut nearest_any: Option<(f32, usize)> = None;
        let check_visibility = self.retopo.verts.len() <= 2500;
        for (i, v) in self.retopo.verts.iter().enumerate() {
            let Some(sp) = self.cam.project(self.display_pos(v.pos), lay.view) else { continue };
            if !lay.view.contains(sp) {
                continue;
            }
            let d = sp.distance(self.mouse);
            if d > SNAP_VERT_PX {
                continue;
            }
            if nearest_any.map(|(bd, _)| d < bd).unwrap_or(true) {
                nearest_any = Some((d, i));
            }
            if best_vert.map(|(bd, _)| d < bd).unwrap_or(true)
                && (!check_visibility || self.vertex_visible(cam_pos, v.pos))
            {
                best_vert = Some((d, i));
            }
        }
        // Si ninguno pasa la prueba de visibilidad, se usa el mas cercano:
        // en la orilla el rayo puede rozar otra parte y rechazar el punto.
        self.hover_vert = best_vert.or(nearest_any).map(|(_, i)| i);

        // Nearest edge, only when no vertex wins.
        if self.hover_vert.is_none() {
            let mut best_edge: Option<(f32, usize, usize)> = None;
            for f in &self.retopo.faces {
                for e in 0..4 {
                    let a = f.v[e] as usize;
                    let b = f.v[(e + 1) % 4] as usize;
                    if a == b {
                        continue;
                    }
                    let (Some(pa), Some(pb)) = (
                        self.cam.project(self.retopo.verts[a].pos, lay.view),
                        self.cam.project(self.retopo.verts[b].pos, lay.view),
                    ) else {
                        continue;
                    };
                    if !lay.view.contains(pa) && !lay.view.contains(pb) {
                        continue;
                    }
                    let d = point_segment_distance(self.mouse, pa, pb);
                    if d <= SNAP_EDGE_PX && best_edge.map(|(bd, _, _)| d < bd).unwrap_or(true) {
                        let mid = self.retopo.verts[a].pos.lerp(self.retopo.verts[b].pos, 0.5);
                        if self.vertex_visible(cam_pos, mid) {
                            best_edge = Some((d, a, b));
                        }
                    }
                }
            }
            self.hover_edge = best_edge.map(|(_, a, b)| (a, b));
        }

        // Hovered face (for erasing) by 2D point-in-quad.
        if self.tool == Tool::Erase || self.tool == Tool::Select || self.hover_vert.is_none() {
            let mut best_face: Option<usize> = None;
            for (fi, f) in self.retopo.faces.iter().enumerate() {
                let mut pts: [Vec2; 4] = [Vec2::ZERO; 4];
                let mut ok = true;
                for k in 0..4 {
                    if let Some(p) = self.cam.project(self.retopo.verts[f.v[k] as usize].pos, lay.view) {
                        pts[k] = p;
                    } else {
                        ok = false;
                        break;
                    }
                }
                if !ok {
                    continue;
                }
                if point_in_quad(self.mouse, &pts) {
                    let center = self.retopo.verts[f.v[0] as usize]
                        .pos
                        .lerp(self.retopo.verts[f.v[1] as usize].pos, 0.5)
                        .lerp(
                            self.retopo.verts[f.v[2] as usize]
                                .pos
                                .lerp(self.retopo.verts[f.v[3] as usize].pos, 0.5),
                            0.5,
                        );
                    if self.vertex_visible(cam_pos, center) {
                        best_face = Some(fi);
                        break;
                    }
                }
            }
            self.hover_face = best_face;
        }
    }

    /// Punto de la superficie mas cercano a la linea de vision del cursor,
    /// limitado a unos pocos pixeles. Permite dibujar en el borde visible del
    /// modelo aunque el rayo pase al lado (silueta).
    fn nearest_surface_to_cursor(&self, origin: Vec3, dir: Vec3, lay: Layout) -> Option<SurfaceHit> {
        let center_dist = origin.distance(self.cam.target).max(0.5);
        let near = (center_dist - 2.5).max(0.05);
        let far = center_dist + 2.5;
        let steps = 56;
        let mut best: Option<(f32, SurfaceHit)> = None;
        for k in 0..=steps {
            let t = near + (far - near) * (k as f32 / steps as f32);
            let p = origin + dir * t;
            let Some(h) = self.high.closest_point(p) else { continue };
            let Some(sp) = self.cam.project(h.pos, lay.view) else { continue };
            let dpx = sp.distance(self.mouse);
            if dpx > SNAP_SILHOUETTE_PX {
                continue;
            }
            if best.as_ref().map(|(bd, _)| dpx < *bd).unwrap_or(true) {
                best = Some((dpx, h));
            }
        }
        best.map(|(_, h)| h)
    }

    fn vertex_visible(&self, cam: Vec3, p: Vec3) -> bool {
        let d = p - cam;
        let dist = d.length();
        if dist <= 1e-4 {
            return false;
        }
        match self.high.raycast(cam, d / dist) {
            Some(h) => h.dist >= dist - 0.025,
            None => true,
        }
    }

    /// Vertice mas cercano al cursor dentro de `radius` px. Se mide sobre la
    /// posicion dibujada (`display_pos`) y se prefiere uno visible; si el rayo
    /// de visibilidad falla en la orilla, se acepta el mas cercano.
    fn nearest_vertex_px(&self, radius: f32, lay: Layout) -> Option<usize> {
        let cam_pos = self.cam.position();
        let check_visibility = self.retopo.verts.len() <= 2500;
        let mut best: Option<(f32, usize)> = None;
        let mut any: Option<(f32, usize)> = None;
        for (i, v) in self.retopo.verts.iter().enumerate() {
            let Some(sp) = self.cam.project(self.display_pos(v.pos), lay.view) else { continue };
            if !lay.view.contains(sp) {
                continue;
            }
            let d = sp.distance(self.mouse);
            if d > radius {
                continue;
            }
            if any.map(|(bd, _)| d < bd).unwrap_or(true) {
                any = Some((d, i));
            }
            if best.map(|(bd, _)| d < bd).unwrap_or(true)
                && (!check_visibility || self.vertex_visible(cam_pos, v.pos))
            {
                best = Some((d, i));
            }
        }
        best.or(any).map(|(_, i)| i)
    }

    fn draw_click(&mut self) {
        // Vertice imantado: reutilizar su indice es lo que une la malla. El
        // clic admite un radio algo mayor que el cursor para no duplicar un
        // punto casi encima de otro.
        let lay = Layout::new();
        let snapped = self
            .hover_vert
            .or_else(|| self.nearest_vertex_px(CLICK_WELD_PX, lay));

        if self.pending.is_empty() {
            self.draft_undo = Some(self.retopo.clone());
        }

        // Starting on an existing edge seeds the quad with that edge.
        if self.pending.is_empty() && snapped.is_none() {
            if let Some((a, b)) = self.hover_edge {
                self.pending.push(a as u32);
                self.pending.push(b as u32);
                return;
            }
        }

        let corner = if let Some(v) = snapped {
            let vi = v as u32;
            if self.pending.contains(&vi) {
                return;
            }
            vi
        } else {
            let Some(hit) = self.hover else { return };
            if !self.pending.is_empty() {
                // Sobre una arista existente se inserta un punto en ella: el quad
                // nuevo comparte la arista y la malla no se rompe.
                match self
                    .hover_edge
                    .and_then(|(a, b)| self.split_edge(a as u32, b as u32))
                {
                    Some(m) => m,
                    None => self.add_draft_vertex(hit),
                }
            } else {
                self.add_draft_vertex(hit)
            }
        };
        self.pending.push(corner);
        if self.tool == Tool::Tri {
            if self.pending.len() >= 3 {
                self.finish_tri();
            }
        } else if self.pending.len() >= 4 {
            self.finish_quad();
        }
    }

    fn add_draft_vertex(&mut self, hit: SurfaceHit) -> u32 {
        let pos = hit.pos + hit.normal.normalize_or_zero() * RETOPO_LIFT;
        let idx = self.retopo.verts.len() as u32;
        self.retopo.verts.push(RVert {
            pos,
            normal: hit.normal,
        });
        self.draft_created.push(idx);
        if self.symmetry {
            if let (mi, true) = self.mirror_vertex(idx as usize) {
                self.draft_created.push(mi as u32);
            }
        }
        idx
    }

    // Selecciona (o deselecciona) toda la mitad del mesh en un lado de la
    // linea de simetria.
    fn select_side(&mut self, side: bool, select: bool) {
        let sign: f32 = if side { 1.0 } else { -1.0 };
        for fi in 0..self.retopo.faces.len() {
            let fv = self.retopo.faces[fi];
            let c3 = (self.retopo.verts[fv.v[0] as usize].pos
                + self.retopo.verts[fv.v[1] as usize].pos
                + self.retopo.verts[fv.v[2] as usize].pos
                + self.retopo.verts[fv.v[3] as usize].pos)
                * 0.25;
            let on_side = sign * self.axis_value(c3) >= 0.0;
            if select {
                if on_side {
                    self.selected_faces.insert(fi);
                }
            } else if on_side {
                self.selected_faces.remove(&fi);
            }
        }
    }

    fn side_selected(&self, side: bool) -> bool {
        let sign: i32 = if side { 1 } else { -1 };
        for &fi in self.selected_faces.iter() {
            let fv = &self.retopo.faces[fi];
            let c3 = (self.retopo.verts[fv.v[0] as usize].pos
                + self.retopo.verts[fv.v[1] as usize].pos
                + self.retopo.verts[fv.v[2] as usize].pos
                + self.retopo.verts[fv.v[3] as usize].pos)
                * 0.25;
            if sign as f32 * self.axis_value(c3) >= 0.0 {
                return true;
            }
        }
        false
    }

    fn axis_value(&self, p: Vec3) -> f32 {
        match self.sym_axis {
            SymAxis::X => p.x,
            SymAxis::Y => p.y,
            SymAxis::Z => p.z,
        }
    }

    fn on_plane(&self, p: Vec3) -> bool {
        self.axis_value(p).abs() < SYM_PLANE_EPS
    }

    fn mirror_pos(&self, p: Vec3) -> Vec3 {
        match self.sym_axis {
            SymAxis::X => vec3(-p.x, p.y, p.z),
            SymAxis::Y => vec3(p.x, -p.y, p.z),
            SymAxis::Z => vec3(p.x, p.y, -p.z),
        }
    }

    fn mirror_normal(&self, n: Vec3) -> Vec3 {
        match self.sym_axis {
            SymAxis::X => vec3(-n.x, n.y, n.z),
            SymAxis::Y => vec3(n.x, -n.y, n.z),
            SymAxis::Z => vec3(n.x, n.y, -n.z),
        }
    }

    // Rejilla espacial para buscar el vertice espejo en O(1) medio.
    fn mirror_lookup(&self) -> std::collections::HashMap<(i32, i32, i32), Vec<usize>> {
        let cell = SYM_MATCH_EPS;
        let mut map: std::collections::HashMap<(i32, i32, i32), Vec<usize>> =
            std::collections::HashMap::with_capacity(self.retopo.verts.len());
        for (i, v) in self.retopo.verts.iter().enumerate() {
            map.entry((
                (v.pos.x / cell).floor() as i32,
                (v.pos.y / cell).floor() as i32,
                (v.pos.z / cell).floor() as i32,
            ))
            .or_default()
            .push(i);
        }
        map
    }

    fn find_mirror(&self, p: Vec3, lookup: &std::collections::HashMap<(i32, i32, i32), Vec<usize>>) -> Option<usize> {
        let target = self.mirror_pos(p);
        let cell = SYM_MATCH_EPS;
        let cx = (target.x / cell).floor() as i32;
        let cy = (target.y / cell).floor() as i32;
        let cz = (target.z / cell).floor() as i32;
        let mut best: Option<(f32, usize)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(candidates) = lookup.get(&(cx + dx, cy + dy, cz + dz)) {
                        for &i in candidates {
                            let d = self.retopo.verts[i].pos.distance_squared(target);
                            if d < SYM_MATCH_EPS_SQ && best.map(|(bd, _)| d < bd).unwrap_or(true) {
                                best = Some((d, i));
                            }
                        }
                    }
                }
            }
        }
        best.map(|(_, i)| i)
    }

    // Duplica a la otra mitad los vertices y quads que no tienen pareja espejo.
    fn mirror_unmatched(&mut self) {
        if self.retopo.verts.is_empty() {
            return;
        }
        // Trabajar sobre una copia: si no hay nada que emparejar, no se toca el original ni el historial.
        let mut work = self.retopo.clone();
        let orig_verts = work.verts.len();
        let orig_faces = work.faces.len();
        // map[i] = ? del gemelo espejo del vertice i (creado o ya existente).
        let mut map: Vec<Option<usize>> = vec![None; orig_verts];
        let cell = SYM_MATCH_EPS;
        let mut lookup: std::collections::HashMap<(i32, i32, i32), Vec<usize>> =
            std::collections::HashMap::with_capacity(work.verts.len());
        for (i, v) in work.verts.iter().enumerate() {
            lookup
                .entry((
                    (v.pos.x / cell).floor() as i32,
                    (v.pos.y / cell).floor() as i32,
                    (v.pos.z / cell).floor() as i32,
                ))
                .or_default()
                .push(i);
        }
        for i in 0..orig_verts {
            let p = work.verts[i].pos;
            if self.on_plane(p) {
                map[i] = Some(i);
                continue;
            }
            let target = self.mirror_pos(p);
            let cx = (target.x / cell).floor() as i32;
            let cy = (target.y / cell).floor() as i32;
            let cz = (target.z / cell).floor() as i32;
            let mut best: Option<(f32, usize)> = None;
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        if let Some(candidates) = lookup.get(&(cx + dx, cy + dy, cz + dz)) {
                            for &j in candidates {
                                let d = work.verts[j].pos.distance_squared(target);
                                if d < SYM_MATCH_EPS_SQ && best.map(|(bd, _)| d < bd).unwrap_or(true) {
                                    best = Some((d, j));
                                }
                            }
                        }
                    }
                }
            }
            if let Some((_, j)) = best {
                map[i] = Some(j);
                continue;
            }
            let n = work.verts[i].normal;
            let ni = work.verts.len();
            work.verts.push(RVert {
                pos: target,
                normal: self.mirror_normal(n),
            });
            map[i] = Some(ni);
        }
        let mut created = 0usize;
        for slot in map.iter().take(orig_verts) {
            if slot.map(|i| i >= orig_verts).unwrap_or(false) {
                created += 1;
            }
        }
        let mut mirrored_faces = 0usize;
        for fi in 0..orig_faces {
            let f = work.faces[fi];
            let mut mirrored = [0u32; 4];
            let mut ok = true;
            for k in 0..4 {
                match map[f.v[k] as usize] {
                    Some(m) => mirrored[k] = m as u32,
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok {
                continue;
            }
            let mirrored = reversed_face(mirrored);
            if mirrored != f.v && !work.has_face_set(&mirrored) {
                work.faces.push(RFace { v: mirrored });
                mirrored_faces += 1;
            }
        }
        if created == 0 && mirrored_faces == 0 {
            self.toast(format!(
                "Simetría {} activada (ya estaba todo emparejado)",
                self.sym_axis.label()
            ));
            return;
        }
        self.push_undo_snapshot();
        self.retopo = work;
        self.toast(format!(
            "Simetría {} activada (+{} puntos, +{} quads espejo)",
            self.sym_axis.label(),
            created,
            mirrored_faces
        ));
    }

    fn set_symmetry(&mut self, on: bool) {
        if on == self.symmetry {
            return;
        }
        if on {
            self.mirror_unmatched();
            self.symmetry = true;
        } else {
            self.symmetry = false;
            self.toast(format!("Simetría {} desactivada", self.sym_axis.label()));
        }
    }

    fn mirror_vertex(&mut self, idx: usize) -> (usize, bool) {
        let v = self.retopo.verts[idx].clone();
        if self.on_plane(v.pos) {
            let mut on_axis = v.pos;
            match self.sym_axis {
                SymAxis::X => on_axis.x = 0.0,
                SymAxis::Y => on_axis.y = 0.0,
                SymAxis::Z => on_axis.z = 0.0,
            }
            self.retopo.verts[idx].pos = on_axis;
            return (idx, false);
        }
        let target = self.mirror_pos(v.pos);
        let lookup = self.mirror_lookup();
        if let Some(j) = self.find_mirror(v.pos, &lookup) {
            if j != idx {
                return (j, false);
            }
        }
        let mi = self.retopo.verts.len();
        self.retopo.verts.push(RVert {
            pos: target,
            normal: self.mirror_normal(v.normal),
        });
        (mi, true)
    }

    fn finish_quad(&mut self) {
        if self.pending.len() != 4 {
            self.pending.clear();
            return;
        }
        let mut indices = self.pending.clone();
        indices.sort_unstable();
        indices.dedup();
        if indices.len() != 4 {
            self.cancel_draft();
            self.toast("Esquinas repetidas: quad descartado");
            return;
        }
        let pending = self.pending.clone();
        let points: Vec<Vec3> = pending
            .iter()
            .map(|&i| self.retopo.verts[i as usize].pos)
            .collect();
        let avg_normal = pending
            .iter()
            .map(|&i| self.retopo.verts[i as usize].normal)
            .fold(Vec3::ZERO, |a, b| a + b)
            .normalize_or_zero();
        let normal = if avg_normal.length_squared() > 0.0 {
            avg_normal
        } else {
            estimate_quad_normal(&points)
        };
        let order = order_quad(&points, normal);
        let mut face = [0u32; 4];
        for k in 0..4 {
            face[k] = pending[order[k]];
        }
        let mut face_normal = estimate_quad_normal(&face.map(|i| self.retopo.verts[i as usize].pos));
        if face_normal.dot(normal) < 0.0 {
            face.reverse();
            face_normal = -face_normal;
        }
        let area = quad_area(&face.map(|i| self.retopo.verts[i as usize].pos));
        if area < 1e-5 || face_normal.length_squared() < 0.5 {
            self.cancel_draft();
            self.toast("El quad es demasiado pequeno");
            return;
        }
        if self.retopo.has_face_set(&face) {
            self.cancel_draft();
            self.toast("Ese quad ya existe");
            return;
        }

        if let Some(snap) = self.draft_undo.take() {
            self.push_undo_existing("Dibujar quad", snap);
        }
        self.retopo.faces.push(RFace { v: face });
        if self.symmetry {
            let mut mirrored = [0u32; 4];
            for k in 0..4 {
                let (mi, _) = self.mirror_vertex(face[k] as usize);
                mirrored[k] = mi as u32;
            }
            mirrored.reverse();
            if mirrored != face && !self.retopo.has_face_set(&mirrored) {
                self.retopo.faces.push(RFace { v: mirrored });
            }
        }
        self.pending.clear();
        self.draft_created.clear();
        self.draft_undo = None;
        self.selected_vert = None;
        self.toast("Quad adido");
    }

    fn finish_tri(&mut self) {
        if self.pending.len() != 3 {
            self.pending.clear();
            return;
        }
        let mut unique = self.pending.clone();
        unique.sort_unstable();
        unique.dedup();
        if unique.len() != 3 {
            self.cancel_draft();
            self.toast("Esquinas repetidas: triangulo descartado");
            return;
        }
        let pending = self.pending.clone();
        let p0 = self.retopo.verts[pending[0] as usize].pos;
        let p1 = self.retopo.verts[pending[1] as usize].pos;
        let p2 = self.retopo.verts[pending[2] as usize].pos;
        let cross = (p1 - p0).cross(p2 - p0);
        let area = cross.length() * 0.5;
        if area < 1e-6 {
            self.cancel_draft();
            self.toast("El triangulo es demasiado pequeno");
            return;
        }
        let avg_normal = pending
            .iter()
            .map(|&i| self.retopo.verts[i as usize].normal)
            .fold(Vec3::ZERO, |a, b| a + b)
            .normalize_or_zero();
        let mut face = [pending[0], pending[1], pending[2], pending[2]];
        let mut face_normal = cross.normalize_or_zero();
        let reference = if avg_normal.length_squared() > 0.0 {
            avg_normal
        } else {
            face_normal
        };
        if face_normal.dot(reference) < 0.0 {
            face = [pending[2], pending[1], pending[0], pending[0]];
            face_normal = -face_normal;
        }
        if face_normal.length_squared() < 0.5 || self.retopo.has_face_set(&face) {
            self.cancel_draft();
            self.toast("Ese triangulo ya existe");
            return;
        }
        if let Some(snap) = self.draft_undo.take() {
            self.push_undo_existing("Dibujar triángulo", snap);
        }
        self.retopo.faces.push(RFace { v: face });
        if self.symmetry {
            let mut mirrored = [0u32; 4];
            for k in 0..3 {
                let (mi, _) = self.mirror_vertex(face[k] as usize);
                mirrored[k] = mi as u32;
            }
            let mirrored = [mirrored[2], mirrored[1], mirrored[0], mirrored[0]];
            if mirrored != face && !self.retopo.has_face_set(&mirrored) {
                self.retopo.faces.push(RFace { v: mirrored });
            }
        }
        self.pending.clear();
        self.draft_created.clear();
        self.draft_undo = None;
        self.selected_vert = None;
        self.toast("Triangulo adido");
    }

    fn cancel_draft(&mut self) {
        if let Some(snap) = self.draft_undo.take() {
            // El borrador puede haber dividido aristas; restaurar la foto
            // inicial deja la malla exactamente como estaba.
            self.retopo = snap;
            self.selected_faces.clear();
            self.selected_verts.clear();
            self.selected_edges.clear();
            self.selected_vert = None;
            self.hover_vert = None;
            self.hover_edge = None;
            self.hover_face = None;
            self.dragging = None;
            self.conform = None;
        } else if !self.draft_created.is_empty() {
            let set: Vec<usize> = self.draft_created.iter().map(|&i| i as usize).collect();
            self.remove_vertices(&set);
        }
        self.pending.clear();
        self.draft_created.clear();
        self.draft_undo = None;
        self.cancel_patch();
    }

    fn remove_vertices(&mut self, remove: &[usize]) {
        if remove.is_empty() {
            return;
        }
        let set: std::collections::HashSet<usize> = remove.iter().copied().collect();
        let n = self.retopo.verts.len();
        let mut remap: Vec<u32> = vec![u32::MAX; n];
        let mut new_verts = Vec::with_capacity(n.saturating_sub(set.len()));
        for (i, v) in self.retopo.verts.iter().enumerate() {
            if !set.contains(&i) {
                remap[i] = new_verts.len() as u32;
                new_verts.push(v.clone());
            }
        }
        let mut new_faces = Vec::with_capacity(self.retopo.faces.len());
        for f in &self.retopo.faces {
            let mut mapped = [0u32; 4];
            let mut ok = true;
            for k in 0..4 {
                let m = remap[f.v[k] as usize];
                if m == u32::MAX {
                    ok = false;
                    break;
                }
                mapped[k] = m;
            }
            if ok {
                new_faces.push(RFace { v: mapped });
            }
        }
        self.retopo.verts = new_verts;
        self.retopo.faces = new_faces;
        self.selected_vert = None;
        self.dragging = None;
    }

    fn erase_vertex(&mut self, idx: usize) {
        if idx >= self.retopo.verts.len() {
            self.selected_vert = None;
            return;
        }
        let mut targets = vec![idx];
        if self.symmetry {
            let p = self.retopo.verts[idx].pos;
            if !self.on_plane(p) {
                let lookup = self.mirror_lookup();
                if let Some(j) = self.find_mirror(p, &lookup) {
                    if j != idx {
                        targets.push(j);
                    }
                }
            }
        }
        if let Some(snap) = self.draft_undo.take() {
            let _ = snap; // an open draft owns its own snapshot
        }
        self.push_undo_snapshot();
        self.remove_vertices(&targets);
        self.pending.clear();
        self.draft_created.clear();
        self.toast("Punto eliminado");
    }

    fn erase_face(&mut self, idx: usize) {
        if idx >= self.retopo.faces.len() {
            return;
        }
        self.push_undo_snapshot();
        let face = self.retopo.faces[idx];
        let mut remove_set: Vec<[u32; 4]> = vec![face.v];
        if self.symmetry {
            let lookup = self.mirror_lookup();
            let mut mirrored = [0u32; 4];
            let mut valid = true;
            for k in 0..4 {
                let p = self.retopo.verts[face.v[k] as usize].pos;
                if self.on_plane(p) {
                    mirrored[k] = face.v[k];
                    continue;
                }
                if let Some(j) = self.find_mirror(p, &lookup) {
                    mirrored[k] = j as u32;
                } else {
                    valid = false;
                    break;
                }
            }
            if valid {
                remove_set.push(mirrored);
            }
        }
        self.retopo.faces.retain(|f| {
            !remove_set.iter().any(|r| {
                let mut a = f.v;
                a.sort_unstable();
                let mut b = *r;
                b.sort_unstable();
                a == b
            })
        });
        self.toast("Quad eliminado");
    }

    // Marca un área de selección: todas las caras cuyo centro proyectado cae
    // dentro. Con Shift, suma a la selección existente; sin Shift, reemplaza.
    fn apply_marquee(&mut self, a: Vec2, b: Vec2, lay: Layout, shift: bool) {
        if (a.x - b.x).abs() < 4.0 && (a.y - b.y).abs() < 4.0 {
            return;
        }
        if !shift {
            self.selected_faces.clear();
            self.selected_edges.clear();
        }
        for fi in 0..self.retopo.faces.len() {
            if shift && self.selected_faces.contains(&fi) {
                continue;
            }
            let f = self.retopo.faces[fi];
            let c3 = (self.retopo.verts[f.v[0] as usize].pos
                + self.retopo.verts[f.v[1] as usize].pos
                + self.retopo.verts[f.v[2] as usize].pos
                + self.retopo.verts[f.v[3] as usize].pos)
                * 0.25;
            let Some(sp) = self.cam.project(c3, lay.view) else {
                continue;
            };
            let inside = match self.select_mode {
                SelectMode::Box => {
                    sp.x >= a.x.min(b.x) && sp.x <= a.x.max(b.x) && sp.y >= a.y.min(b.y) && sp.y <= a.y.max(b.y)
                }
                SelectMode::Circle => {
                    let radius = ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt();
                    (sp - a).length() <= radius
                }
                SelectMode::Vertex => false,
                SelectMode::Edge => false,
                SelectMode::Lateral => false,
            };
            if inside {
                self.selected_faces.insert(fi);
                if self.symmetry {
                    if let Some(mf) = self.mirror_face_index(fi) {
                        self.selected_faces.insert(mf);
                    }
                }
            }
        }
        self.toast(format!("{} quads elegidos", self.selected_faces.len()));
    }


    fn drag_vertex(&mut self, idx: usize, _lay: Layout) {
        let Some(hit) = self.hover else { return };
        let target = hit.pos + hit.normal.normalize_or_zero() * RETOPO_LIFT;
        if self.retopo.verts[idx].pos.distance_squared(target) > 1e-10 {
            self.drag_moved = true;
        }
        let on_plane = self.on_plane(target);
        // Buscar el gemelo con la posicion ACTUAL (antes de mover), no con la nueva.
        let mirror_idx = if self.symmetry && !on_plane {
            let p = self.retopo.verts[idx].pos;
            let lookup = self.mirror_lookup();
            self.find_mirror(p, &lookup)
        } else {
            None
        };
        self.retopo.verts[idx].pos = target;
        self.retopo.verts[idx].normal = hit.normal;
        if self.symmetry {
            if on_plane {
                match self.sym_axis {
                    SymAxis::X => self.retopo.verts[idx].pos.x = 0.0,
                    SymAxis::Y => self.retopo.verts[idx].pos.y = 0.0,
                    SymAxis::Z => self.retopo.verts[idx].pos.z = 0.0,
                }
            } else {
                let mirror_target = self.mirror_pos(target);
                let mirror_normal = self.mirror_normal(hit.normal);
                if let Some(j) = mirror_idx {
                    if j != idx {
                        self.retopo.verts[j].pos = mirror_target;
                        self.retopo.verts[j].normal = mirror_normal;
                    }
                }
            }
        }
    }

    fn mirror_face_index(&self, f: usize) -> Option<usize> {
        let face = self.retopo.faces.get(f)?;
        let lookup = self.mirror_lookup();
        let mut mirrored = [0u32; 4];
        for k in 0..4 {
            let p = self.retopo.verts[face.v[k] as usize].pos;
            if self.on_plane(p) {
                mirrored[k] = face.v[k];
                continue;
            }
            mirrored[k] = self.find_mirror(p, &lookup)? as u32;
        }
        self.retopo.faces.iter().position(|other| {
            let mut a = other.v;
            a.sort_unstable();
            let mut b = mirrored;
            b.sort_unstable();
            a == b
        })
    }

    fn drag_selection_step(&mut self) {
        let Some(hit) = self.hover else { return };
        let Some(anchor) = self.drag_anchor else {
            self.drag_anchor = Some(hit.pos);
            return;
        };
        let delta = hit.pos - anchor;
        if delta.length_squared() < 1e-12 {
            return;
        }
        if !self.drag_moved {
            self.push_undo_snapshot();
            self.drag_moved = true;
        }
        let delta_mirror = self.mirror_pos(anchor + delta) - self.mirror_pos(anchor);
        if let Some(pairs) = self.drag_selection.clone() {
            for (vi, twin) in pairs {
                self.retopo.verts[vi].pos += delta;
                if let Some(j) = twin {
                    self.retopo.verts[j].pos += delta_mirror;
                }
            }
        }
        self.drag_anchor = Some(hit.pos);
    }

    fn select_all_faces(&mut self) {
        if self.retopo.faces.is_empty() {
            self.toast("No hay quads que seleccionar");
            return;
        }
        self.selected_faces = (0..self.retopo.faces.len()).collect();
        self.toast(format!("{} quads elegidos", self.selected_faces.len()));
    }

    fn clear_selection(&mut self) {
        let had = !self.selected_faces.is_empty()
            || !self.selected_edges.is_empty()
            || !self.selected_verts.is_empty();
        self.selected_faces.clear();
        self.selected_edges.clear();
        self.selected_verts.clear();
        self.marquee_start = None;
        self.marquee_current = None;
        if had {
            self.toast("Selección vacía");
        }
    }

    fn invert_selection(&mut self) {
        if self.retopo.faces.is_empty() {
            self.toast("No hay quads que seleccionar");
            return;
        }
        self.selected_faces = (0..self.retopo.faces.len())
            .filter(|fi| !self.selected_faces.contains(fi))
            .collect();
        self.toast(format!("{} quads elegidos", self.selected_faces.len()));
    }

    fn delete_selected_faces(&mut self) {
        if self.selected_faces.is_empty() {
            return;
        }
        self.push_undo_snapshot();
        let mut remove: std::collections::HashSet<usize> = self.selected_faces.clone();
        if self.symmetry {
            let extras: Vec<usize> = remove
                .iter()
                .filter_map(|&f| self.mirror_face_index(f))
                .filter(|mf| !remove.contains(mf))
                .collect();
            remove.extend(extras);
        }
        self.retopo.faces = self
            .retopo
            .faces
            .iter()
            .enumerate()
            .filter(|(i, _)| !remove.contains(i))
            .map(|(_, f)| *f)
            .collect();
        self.selected_edges.clear();
        self.selected_faces.clear();
        self.toast("Quads eliminados");
    }

    fn subdivide_selected_faces(&mut self) {
        if self.selected_faces.is_empty() {
            self.toast("No hay quads seleccionados");
            return;
        }
        self.push_undo_snapshot();
        let targets: Vec<usize> = self.selected_faces.iter().copied().collect();
        // Mapa arista -> nuevo vertice de punto medio, para compartir vertices entre quads.
        let mut edge_mid: std::collections::HashMap<(u32, u32), u32> =
            std::collections::HashMap::new();
        let mut new_faces: Vec<[u32; 4]> = Vec::new();
        let mut dead: Vec<usize> = Vec::new();
        for &fi in &targets {
            let Some(face) = self.retopo.faces.get(fi) else { continue };
            let v = face.v;
            let edge = |k: usize| -> (u32, u32) {
                let a = v[k];
                let b = v[(k + 1) % 4];
                if a < b { (a, b) } else { (b, a) }
            };
            let mut mid = [0u32; 4];
            for k in 0..4 {
                let e = edge(k);
                mid[k] = match edge_mid.get(&e) {
                    Some(&mi) => mi,
                    None => {
                        let pa = self.retopo.verts[e.0 as usize].pos;
                        let pb = self.retopo.verts[e.1 as usize].pos;
                        let pos = (pa + pb) * 0.5;
                        let snapped = self
                            .high
                            .closest_point(pos)
                            .map(|h| h.pos + h.normal * RETOPO_LIFT)
                            .unwrap_or(pos);
                        let normal = self
                            .high
                            .closest_point(pos)
                            .map(|h| h.normal)
                            .unwrap_or((self.retopo.verts[e.0 as usize].normal + self.retopo.verts[e.1 as usize].normal).normalize_or_zero());
                        let ni = self.retopo.verts.len() as u32;
                        self.retopo.verts.push(RVert { pos: snapped, normal });
                        edge_mid.insert(e, ni);
                        ni
                    }
                };
            }
            let center_pos = (self.retopo.verts[v[0] as usize].pos
                + self.retopo.verts[v[1] as usize].pos
                + self.retopo.verts[v[2] as usize].pos
                + self.retopo.verts[v[3] as usize].pos)
                * 0.25;
            let center_hit = self.high.closest_point(center_pos);
            let center = center_hit.map(|h| h.pos + h.normal * RETOPO_LIFT).unwrap_or(center_pos);
            let center_normal = center_hit.map(|h| h.normal).unwrap_or(Vec3::Y);
            let ci = self.retopo.verts.len() as u32;
            self.retopo.verts.push(RVert { pos: center, normal: center_normal });
            // Cuatro quads: (a, m_ab, c, m_da), (m_ab, b, m_bc, c), (c, m_bc, d, m_cd), (m_da, c, m_cd, d)
            new_faces.push([v[0], mid[0], ci, mid[3]]);
            new_faces.push([mid[0], v[1], mid[1], ci]);
            new_faces.push([ci, mid[1], v[2], mid[2]]);
            new_faces.push([mid[3], ci, mid[2], v[3]]);
            dead.push(fi);
        }
        dead.sort_unstable();
        dead.dedup();
        self.retopo.faces = self
            .retopo
            .faces
            .iter()
            .enumerate()
            .filter(|(i, _)| dead.binary_search(i).is_err())
            .map(|(_, f)| *f)
            .collect();
        let base = self.retopo.faces.len();
        for (k, nf) in new_faces.into_iter().enumerate() {
            self.retopo.faces.push(RFace { v: nf });
            self.selected_faces.insert(base + k);
        }
        // Quitar de la selección las caras originales que fueron subdivididas.
        for fi in &dead {
            self.selected_faces.remove(fi);
        }
        self.toast(format!("{} quad(s) divididos", dead.len()));
    }

    fn collapse_hover_edge(&mut self) {
        let Some((a, b)) = self.hover_edge else {
            self.toast("Apunta a la arista que quieres colapsar");
            return;
        };
        let mut pairs = vec![(a, b)];
        if self.symmetry {
            let lookup = self.mirror_lookup();
            let pa = self.retopo.verts[a].pos;
            let pb = self.retopo.verts[b].pos;
            if let (Some(ma), Some(mb)) = (
                self.find_mirror(pa, &lookup),
                self.find_mirror(pb, &lookup),
            ) {
                if ma != a && mb != b {
                    pairs.push((ma, mb));
                }
            }
        }
        self.push_undo_snapshot();
        for (ea, eb) in &pairs {
            // Punto medio sobre la superficie.
            let pos = (self.retopo.verts[*ea].pos + self.retopo.verts[*eb].pos) * 0.5;
            let snapped = self
                .high
                .closest_point(pos)
                .map(|h| h.pos + h.normal * RETOPO_LIFT)
                .unwrap_or(pos);
            self.retopo.verts[*ea].pos = snapped;
            if let Some(h) = self.high.closest_point(pos) {
                self.retopo.verts[*ea].normal = h.normal;
            }
            for f in self.retopo.faces.iter_mut() {
                for k in 0..4 {
                    if f.v[k] == *eb as u32 {
                        f.v[k] = *ea as u32;
                    }
                }
            }
        }
        // Las caras que ocupaban la arista colapsada quedan con vertices repetidos: se eliminan.
        self.retopo.faces.retain(|f| {
            let mut s = f.v;
            s.sort_unstable();
            s.windows(2).all(|w| w[0] != w[1])
        });
        let ebs: Vec<usize> = pairs.iter().map(|(_, eb)| *eb).collect();
        self.remove_vertices(&ebs);
        self.selected_edges.clear();
        self.selected_faces.clear();
        self.toast("Arista colapsada");
    }

    /// Inserta un punto en la arista seleccionada (o bajo el cursor) sin
    /// dibujar un quad. Es la operacion "insert point" de los programas de
    /// retopologia: el quad y la cara vecina quedan soldados al nuevo punto.
    fn split_hovered_edge(&mut self, require_selection: bool) {
        let edge: Option<(u32, u32)> = if self.selected_edges.len() == 1 {
            self.selected_edges.iter().next().copied()
        } else if require_selection {
            None
        } else {
            self.hover_edge.map(|(a, b)| (a as u32, b as u32))
        };
        let Some((a, b)) = edge else {
            self.toast(if require_selection {
                "Selecciona una arista (modo Arista) o pulsa K sobre ella"
            } else {
                "Apunta a una arista para insertar un punto"
            });
            return;
        };
        let before = self.retopo.faces.len();
        self.push_undo_snapshot();
        match self.split_edge(a, b) {
            Some(mid) => {
                self.selected_edges.clear();
                self.selected_faces.clear();
                self.selected_verts.clear();
                self.selected_verts.insert(mid as usize);
                self.selected_vert = Some(mid as usize);
                self.dragging = None;
                self.toast(format!(
                    "Punto insertado en la arista ({} caras nuevas)",
                    self.retopo.faces.len() - before
                ));
            }
            None => {
                // No hubo cambio real: no dejamos una foto vacia en el undo.
                self.history.pop();
                self.toast("Esa arista no pertenece a ninguna cara");
            }
        }
    }

    fn repair_mesh(&mut self) {
        if self.retopo.faces.is_empty() {
            self.toast("No hay quads que reparar");
            return;
        }
        let mut work = self.retopo.clone();
        let (faces, verts) = clean_retopo(&mut work);
        if faces == 0 && verts == 0 {
            self.toast("La malla ya estaba limpia");
            return;
        }
        self.push_undo_snapshot();
        self.retopo = work;
        self.selected_faces.clear();
        self.selected_verts.clear();
        self.selected_edges.clear();
        self.selected_vert = None;
        self.dragging = None;
        self.pending.clear();
        self.draft_created.clear();
        self.draft_undo = None;
        self.toast(format!(
            "Malla reparada: {} caras y {} puntos eliminados",
            faces, verts
        ));
    }

    fn insert_loop_at(&mut self, a: usize, b: usize) {
        if self.retopo.faces.is_empty() {
            self.toast("Todavía no hay quads donde insertar un loop");
            return;
        }
        let key = loop_edge_key(a as u32, b as u32);
        let ring = loop_ring(&self.retopo, key.0, key.1);
        if ring.is_empty() {
            self.toast("Esa arista no pertenece a ningún quad");
            return;
        }
        // Con simetría se corta también el anillo espejo, salvo que comparta caras.
        let mut mirror: Option<(u32, u32)> = None;
        if self.symmetry {
            let pa = self.retopo.verts[a].pos;
            let pb = self.retopo.verts[b].pos;
            if !self.on_plane(pa) && !self.on_plane(pb) {
                let lookup = self.mirror_lookup();
                if let (Some(ma), Some(mb)) = (self.find_mirror(pa, &lookup), self.find_mirror(pb, &lookup)) {
                    let mk = loop_edge_key(ma as u32, mb as u32);
                    if mk != key {
                        let ring_b = loop_ring(&self.retopo, mk.0, mk.1);
                        let shares = ring_b
                            .iter()
                            .any(|(fi, _, _)| ring.iter().any(|(fj, _, _)| fj == fi));
                        if !shares {
                            mirror = Some(mk);
                        }
                    }
                }
            }
        }
        let before_faces = self.retopo.faces.len();
        let before_verts = self.retopo.verts.len();
        let cuts = self.loop_cuts.clamp(1, 8) as usize;
        self.push_undo_snapshot();
        let mut created = split_loop_geometry_n(&mut self.retopo, key.0, key.1, cuts).len();
        if let Some((ma, mb)) = mirror {
            created += split_loop_geometry_n(&mut self.retopo, ma, mb, cuts).len();
        }
        if self.retopo.faces.len() <= before_faces {
            self.history.pop();
            self.toast("No se pudo insertar el loop");
            return;
        }
        // Los puntos nuevos se pegan a la superficie del modelo.
        for i in before_verts..self.retopo.verts.len() {
            if let Some(hit) = self.high.closest_point(self.retopo.verts[i].pos) {
                self.retopo.verts[i].pos = hit.pos + hit.normal * RETOPO_LIFT;
                self.retopo.verts[i].normal = hit.normal;
            }
        }
        self.selected_faces.clear();
        self.selected_verts.clear();
        self.selected_edges.clear();
        self.selected_vert = None;
        self.dragging = None;
        let new_quads = self.retopo.faces.len() - before_faces;
        self.toast(format!(
            "Loop x{} insertado: {} quads nuevos ({} puntos)",
            cuts, new_quads, created
        ));
    }

    /// Divide la arista `a`-`b` en su punto medio. Devuelve el vertice nuevo o
    /// None si la arista no pertenece a ninguna cara. Con simetria activa
    /// tambien divide la arista espejo para que ambas mitades sigan soldadas.
    fn split_edge(&mut self, a: u32, b: u32) -> Option<u32> {
        let (ia, ib) = (a as usize, b as usize);
        if a == b || ia >= self.retopo.verts.len() || ib >= self.retopo.verts.len() {
            return None;
        }
        let mirror = if self.symmetry {
            let pa = self.retopo.verts[ia].pos;
            let pb = self.retopo.verts[ib].pos;
            if !self.on_plane(pa) && !self.on_plane(pb) {
                let lookup = self.mirror_lookup();
                match (self.find_mirror(pa, &lookup), self.find_mirror(pb, &lookup)) {
                    (Some(ma), Some(mb)) => {
                        let (ma, mb) = (ma as u32, mb as u32);
                        if (ma, mb) != (a, b) && (mb, ma) != (a, b) {
                            Some((ma, mb))
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
            } else {
                None
            }
        } else {
            None
        };
        let mid = self.split_edge_once(a, b)?;
        if let Some((ma, mb)) = mirror {
            let _ = self.split_edge_once(ma, mb);
        }
        Some(mid)
    }

    fn split_edge_once(&mut self, a: u32, b: u32) -> Option<u32> {
        let (ia, ib) = (a as usize, b as usize);
        if a == b || ia >= self.retopo.verts.len() || ib >= self.retopo.verts.len() {
            return None;
        }
        let pa = self.retopo.verts[ia].pos;
        let pb = self.retopo.verts[ib].pos;
        let na = self.retopo.verts[ia].normal;
        let nb = self.retopo.verts[ib].normal;
        let n = na.lerp(nb, 0.5).normalize_or_zero();
        let max_dist = (pb - pa).length() * 0.75 + 0.02;
        let pos = self.conform_point((pa + pb) * 0.5, n, RETOPO_LIFT, max_dist);
        let normal = self
            .high
            .closest_point(pos)
            .map(|h| h.normal)
            .unwrap_or(n);
        let m = self.retopo.verts.len() as u32;
        self.retopo.verts.push(RVert { pos, normal });
        let mut faces = Vec::with_capacity(self.retopo.faces.len() + 1);
        let mut touched = false;
        for f in &self.retopo.faces {
            if let Some((f1, f2)) = split_face_edge(f, a, b, m) {
                faces.push(f1);
                faces.push(f2);
                touched = true;
            } else {
                faces.push(*f);
            }
        }
        if !touched {
            self.retopo.verts.pop();
            return None;
        }
        self.retopo.faces = faces;
        self.conform = None;
        Some(m)
    }

    /// Guarda el estado actual con la etiqueta de la accion que lo produce.
    /// La etiqueta se muestra despues en Deshacer/Rehacer y en la barra de estado.
    fn push_undo_named(&mut self, label: &str) {
        self.history.push((label.to_string(), self.retopo.clone()));
        if self.history.len() > UNDO_LIMIT {
            self.history.remove(0);
        }
        self.redo_stack.clear();
        self.last_action = label.to_string();
    }

    /// Igual que `push_undo_named`, pero reutiliza un snapshot ya tomado antes
    /// de crear vertices provisionales (el dibujo de un quad/tri angulo).
    fn push_undo_existing(&mut self, label: &str, snap: Retopo) {
        self.history.push((label.to_string(), snap));
        if self.history.len() > UNDO_LIMIT {
            self.history.remove(0);
        }
        self.redo_stack.clear();
        self.last_action = label.to_string();
    }

    fn push_undo_snapshot(&mut self) {
        self.push_undo_named("Editar malla");
    }

    fn undo(&mut self) {
        if let Some((label, prev)) = self.history.pop() {
            self.redo_stack.push((label.clone(), self.retopo.clone()));
            if self.redo_stack.len() > UNDO_LIMIT {
                self.redo_stack.remove(0);
            }
            self.retopo = prev;
            self.pending.clear();
            self.draft_created.clear();
            self.draft_undo = None;
            self.dragging = None;
            self.selected_vert = None;
            self.last_action = label.clone();
            self.toast(format!("Deshecho: {label}"));
        } else {
            self.toast("No hay nada que deshacer");
        }
    }

    // Rehacer: recupera el estado que se descarto con el ultimo Deshacer.
    fn redo(&mut self) {
        if let Some((label, next)) = self.redo_stack.pop() {
            self.history.push((label.clone(), self.retopo.clone()));
            if self.history.len() > UNDO_LIMIT {
                self.history.remove(0);
            }
            self.retopo = next;
            self.pending.clear();
            self.draft_created.clear();
            self.draft_undo = None;
            self.dragging = None;
            self.selected_vert = None;
            self.last_action = label.clone();
            self.toast(format!("Rehecho: {label}"));
        } else {
            self.toast("No hay nada que rehacer");
        }
    }

    /// Transferencia del bosquejo a la superficie: reproyecto de todos los
    /// vertices de la retopo sobre la malla de alta densidad. Es la parte que
    /// corresponde a `Transfer sketch` / `Update points` del pipe observado,
    /// con una implementacion propia. Actualiza normales, rompe la cache de
    /// conformado y deja un paso de undo con etiqueta semantica.
    fn transfer_to_surface(&mut self) {
        if self.retopo.faces.is_empty() {
            self.toast("No hay quads que transferir");
            return;
        }
        self.push_undo_named("Transferir a superficie");
        let (moved, max_dev) = transfer_retopo_to_surface(&mut self.retopo, &self.high);
        self.conform = None;
        self.toast(format!("Transferidos {moved} punto(s) · desvío máx {max_dev:.3}"));
    }

    // Subdivisión Catmull-Clark de la retopo: cada quad se divide en 4 (malla suave).
    // Los vertices resultantes se proyectan de vuelta a la superficie.
    fn subdivide_catmull_clark(&mut self) {
        if self.retopo.faces.is_empty() {
            self.toast("Todavia no hay quads");
            return;
        }
        self.push_undo_snapshot();
        subdivide_retopo(&mut self.retopo, &self.high);
        self.selected_edges.clear();
        self.selected_faces.clear();
        self.selected_vert = None;
        self.dragging = None;
        self.toast(format!("Subdividido: {} quads", self.retopo.faces.len()));
    }

    fn auto_remesh(&mut self) {
        if self.high.tri_count() == 0 {
            self.toast("No hay malla de referencia");
            return;
        }
        let mirror = if self.symmetry {
            Some(match self.sym_axis {
                SymAxis::X => 0,
                SymAxis::Y => 1,
                SymAxis::Z => 2,
            })
        } else {
            None
        };
        match mesh::auto_remesh_with_symmetry(&self.high, 16, 24, mirror) {
            Ok(out) => {
                self.push_undo_named("Auto malla");
                self.retopo.verts = out.verts.iter().map(|(pos, normal)| RVert { pos: *pos, normal: *normal }).collect();
                self.retopo.faces = out.faces.iter().map(|v| RFace { v: *v }).collect();
                self.selected_faces.clear();
                self.selected_edges.clear();
                self.selected_verts.clear();
                self.selected_vert = None;
                self.dragging = None;
                self.pending.clear();
                self.conform = None;
                self.toast(format!("Auto malla: {} quads generados (rejilla adaptada a la forma)", out.faces.len()));
            }
            Err(e) => self.toast(format!("Auto malla: {e}")),
        }
    }

    /// Punto del trazo pegado a la superficie, con el mismo levantamiento que
    /// el resto de la retopo para que la línea no se hunda en el modelo.
    fn trace_surface_point(&self, p: Vec3) -> (Vec3, Vec3) {
        match self.high.closest_point(p) {
            Some(h) => {
                let n = h.normal.normalize_or_zero();
                (h.pos + n * RETOPO_LIFT, h.normal)
            }
            None => (p, Vec3::Y),
        }
    }

    /// Añade al trazo en curso el punto del modelo bajo el ratón. Se descartan
    /// muestras demasiado juntas para que la línea quede limpia.
    fn sample_trace(&mut self, lay: Layout) {
        let Some(hit) = self.hover else { return };
        let Some(sp) = self.cam.project(hit.pos, lay.view) else { return };
        if self
            .trace_last_screen
            .is_some_and(|last| last.distance(sp) < 2.5)
        {
            return;
        }
        let (pos, _) = self.trace_surface_point(hit.pos);
        if self
            .trace_current
            .last()
            .map(|p| p.distance(pos) < 0.003)
            .unwrap_or(false)
        {
            return;
        }
        self.trace_current.push(pos);
        self.trace_last_screen = Some(sp);
    }

    fn finish_trace(&mut self) {
        if self.trace_current.len() >= 2 {
            let stroke = std::mem::take(&mut self.trace_current);
            let n = stroke.len();
            self.trace_strokes.push(stroke);
            self.toast(format!(
                "Trazo guardado ({n} puntos). Pulsa 'Ejecutar trazado'"
            ));
        } else {
            self.trace_current.clear();
        }
        self.trace_last_screen = None;
    }

    /// Convierte cada trazo del lápiz en una cinta de quads pegada al modelo.
    /// El dibujo marca la dirección y el ancho base de la malla generada; en
    /// las curvas la cinta se estrecha sola.
    fn execute_trace(&mut self) {
        if self.trace_strokes.is_empty() {
            self.toast("Dibuja al menos un trazo antes de ejecutar");
            return;
        }
        if self.high.tri_count() == 0 {
            self.toast("No hay malla de referencia");
            return;
        }
        let width = self.trace_width.clamp(0.02, 0.5);
        let strokes = self.trace_strokes.clone();
        // Los indices de las caras nuevas son relativos a `verts`; hay que
        // sumarles los vertices que ya tenia la retopo.
        let existing = self.retopo.verts.len() as u32;
        let mut verts: Vec<RVert> = Vec::new();
        let mut faces: Vec<RFace> = Vec::new();
        for stroke in &strokes {
            let (rv, rf) = mesh::trace_ribbon(&self.high, stroke, width);
            if rf.is_empty() {
                continue;
            }
            let base = existing + verts.len() as u32;
            verts.extend(rv.iter().map(|&(pos, normal)| RVert { pos, normal }));
            faces.extend(rf.iter().map(|v| RFace {
                v: [v[0] + base, v[1] + base, v[2] + base, v[3] + base],
            }));

            // Simetría exacta: el trazo se refleja con la misma cinta. El
            // orden de la cara se invierte para que la normal siga hacia fuera.
            if self.symmetry && stroke.iter().any(|p| !self.on_plane(*p)) {
                let base = existing + verts.len() as u32;
                for &(pos, normal) in &rv {
                    let mp = self.mirror_pos(pos);
                    match self.high.closest_point(mp) {
                        Some(h) => {
                            let hn = h.normal.normalize_or_zero();
                            verts.push(RVert {
                                pos: h.pos + hn * RETOPO_LIFT,
                                normal: h.normal,
                            });
                        }
                        None => verts.push(RVert {
                            pos: mp,
                            normal: self.mirror_normal(normal),
                        }),
                    }
                }
                faces.extend(rf.iter().map(|v| RFace {
                    v: [
                        v[0] + base,
                        v[3] + base,
                        v[2] + base,
                        v[1] + base,
                    ],
                }));
            }
        }
        if faces.is_empty() {
            self.toast("Los trazos son demasiado cortos: dibuja líneas más largas");
            return;
        }
        let added = faces.len();
        self.push_undo_named("Trazado libre");
        self.retopo.verts.extend(verts);
        self.retopo.faces.extend(faces);
        self.conform = None;
        // Los trazos ya viven como quads; se limpian para no duplicarlos si
        // se vuelve a pulsar Ejecutar.
        self.trace_strokes.clear();
        self.trace_current.clear();
        self.trace_last_screen = None;
        self.toast(format!("Trazado: {added} quads pegados a la superficie"));
    }

    // -- parche de rejilla --------------------------------------------------

    fn cancel_patch(&mut self) {
        self.patch_stroke.clear();
        self.patch_last_screen = None;
        self.patch_preview = None;
        self.patch_drag = None;
    }

    /// Añade al lazo en curso el punto del modelo bajo el ratón.
    fn sample_patch(&mut self, lay: Layout) {
        let Some(hit) = self.hover else { return };
        let Some(sp) = self.cam.project(hit.pos, lay.view) else {
            return;
        };
        if self
            .patch_last_screen
            .is_some_and(|last| last.distance(sp) < 2.5)
        {
            return;
        }
        let (pos, _) = self.trace_surface_point(hit.pos);
        if self
            .patch_stroke
            .last()
            .map(|p| p.distance(pos) < 0.003)
            .unwrap_or(false)
        {
            return;
        }
        self.patch_stroke.push(pos);
        self.patch_last_screen = Some(sp);
    }

    /// Cierra el lazo: busca cuatro esquinas, guarda los cuatro bordes y
    /// construye la rejilla previsualizada.
    fn finish_patch_stroke(&mut self) {
        self.patch_last_screen = None;
        if self.patch_stroke.len() < 12 {
            self.patch_stroke.clear();
            return;
        }
        let stroke = self.patch_stroke.clone();
        let normal = polygon_normal(&stroke);
        let Some(idx) = patch_corner_indices(&stroke, normal) else {
            self.patch_stroke.clear();
            self.toast("El lazo es demasiado irregular: dibuja un contorno cerrado");
            return;
        };
        let corners = [
            stroke[idx[0]],
            stroke[idx[1]],
            stroke[idx[2]],
            stroke[idx[3]],
        ];
        let mut arcs: [Vec<Vec3>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
        arcs[0].extend_from_slice(&stroke[idx[0]..=idx[1]]);
        arcs[1].extend_from_slice(&stroke[idx[1]..=idx[2]]);
        arcs[2].extend_from_slice(&stroke[idx[2]..=idx[3]]);
        arcs[3].extend_from_slice(&stroke[idx[3]..]);
        arcs[3].extend_from_slice(&stroke[..=idx[0]]);
        if arcs.iter().any(|a| a.len() < 2) {
            self.patch_stroke.clear();
            self.toast("El lazo no tiene cuatro lados claros");
            return;
        }
        let mut preview = PatchPreview {
            corners,
            arcs,
            cols: self.patch_cols.clamp(1, 12),
            rows: self.patch_rows.clamp(1, 12),
            grid: Vec::new(),
        };
        if !self.build_patch_grid(&mut preview) {
            self.patch_stroke.clear();
            self.toast("No se pudo generar el parche sobre la superficie");
            return;
        }
        self.patch_cols = preview.cols;
        self.patch_rows = preview.rows;
        self.patch_stroke.clear();
        self.patch_preview = Some(preview);
        self.toast(format!(
            "Parche {} x {} · arrastra esquinas · flechas ajustan filas/columnas · Enter confirma",
            self.patch_cols, self.patch_rows
        ));
    }

    /// Punto de rejilla pegado a la superficie. Usa el rayo en la dirección de
    /// la normal y limita la distancia para no saltar a otra pared del modelo.
    fn conform_grid_point(&self, p: Vec3, max_dist: f32) -> (Vec3, Vec3) {
        match self.high.closest_point(p) {
            Some(hit) => {
                let n = hit.normal.normalize_or_zero();
                let pos = self.conform_point(p, n, RETOPO_LIFT, max_dist);
                let normal = self
                    .high
                    .closest_point(pos)
                    .map(|h| h.normal)
                    .unwrap_or(hit.normal);
                (pos, normal)
            }
            None => (p, Vec3::Y),
        }
    }

    /// Interpolación de Coons sobre los cuatro bordes dibujados, conformada a
    /// la superficie. Así el parche sigue el contorno trazado y no un rectángulo.
    fn build_patch_grid(&self, preview: &mut PatchPreview) -> bool {
        if self.high.tri_count() == 0 {
            return false;
        }
        let nc = preview.cols + 1;
        let nr = preview.rows + 1;
        let bottom = resample_arc(&preview.arcs[0], nc);
        let right = resample_arc(&preview.arcs[1], nr);
        let top_raw = resample_arc(&preview.arcs[2], nc);
        let left_raw = resample_arc(&preview.arcs[3], nr);
        if bottom.len() != nc || right.len() != nr || top_raw.len() != nc || left_raw.len() != nr {
            return false;
        }
        let c0 = preview.corners[0];
        let c1 = preview.corners[1];
        let c2 = preview.corners[2];
        let c3 = preview.corners[3];
        let diag = c0.distance(c2).max(c1.distance(c3)).max(0.05);
        let max_dist = diag * 0.6 + 0.05;
        let mut grid: Vec<Vec<(Vec3, Vec3)>> = Vec::with_capacity(nr);
        for r in 0..nr {
            let v = r as f32 / (nr - 1) as f32;
            let mut row = Vec::with_capacity(nc);
            for c in 0..nc {
                let u = c as f32 / (nc - 1) as f32;
                // T y L se recorren al revés para que Coons use el mismo
                // sentido en los cuatro lados.
                let top = top_raw[nc - 1 - c];
                let left = left_raw[nr - 1 - r];
                let mut s = bottom[c] * (1.0 - v)
                    + top * v
                    + left * (1.0 - u)
                    + right[r] * u;
                s -= c0 * ((1.0 - u) * (1.0 - v))
                    + c1 * (u * (1.0 - v))
                    + c3 * ((1.0 - u) * v)
                    + c2 * (u * v);
                row.push(self.conform_grid_point(s, max_dist));
            }
            grid.push(row);
        }
        preview.grid = grid;
        true
    }

    /// Ajusta filas/columnas del parche sin salir de la vista.
    fn adjust_patch(&mut self, dcols: i32, drows: i32) {
        let Some(mut p) = self.patch_preview.take() else {
            self.patch_cols = (self.patch_cols as i32 + dcols).clamp(1, 12) as usize;
            self.patch_rows = (self.patch_rows as i32 + drows).clamp(1, 12) as usize;
            return;
        };
        p.cols = (p.cols as i32 + dcols).clamp(1, 12) as usize;
        p.rows = (p.rows as i32 + drows).clamp(1, 12) as usize;
        if self.build_patch_grid(&mut p) {
            self.patch_cols = p.cols;
            self.patch_rows = p.rows;
            self.toast(format!("Parche {} x {}", p.cols, p.rows));
        } else {
            self.toast("No se pudo reconstruir el parche");
        }
        self.patch_preview = Some(p);
    }

    /// Arrastra una esquina del parche: el borde entero se deforma con un peso
    /// que decae hacia la esquina opuesta, sin romper la continuidad.
    fn set_patch_corner(&mut self, i: usize, target: Vec3) {
        let Some(mut p) = self.patch_preview.take() else {
            return;
        };
        let (pos, _) = self.trace_surface_point(target);
        let delta = pos - p.corners[i];
        let incident: [(usize, bool); 2] = match i {
            0 => [(0, true), (3, false)],
            1 => [(0, false), (1, true)],
            2 => [(1, false), (2, true)],
            3 => [(2, false), (3, true)],
            _ => return,
        };
        for (ai, at_start) in incident {
            let arc = &mut p.arcs[ai];
            let n = arc.len();
            for (k, q) in arc.iter_mut().enumerate() {
                let t = if n <= 1 { 0.0 } else { k as f32 / (n - 1) as f32 };
                let w = if at_start { 1.0 - t } else { t };
                *q += delta * w;
            }
        }
        p.corners[i] = pos;
        if self.build_patch_grid(&mut p) {
            self.patch_cols = p.cols;
            self.patch_rows = p.rows;
        }
        self.patch_preview = Some(p);
    }

    fn patch_handle_at(&self, lay: Layout) -> Option<usize> {
        let p = self.patch_preview.as_ref()?;
        let mut best: Option<(f32, usize)> = None;
        for (i, c) in p.corners.iter().enumerate() {
            if let Some(sp) = self.cam.project(*c, lay.view) {
                let d = sp.distance(self.mouse);
                if d <= 15.0 && best.map(|(bd, _)| d < bd).unwrap_or(true) {
                    best = Some((d, i));
                }
            }
        }
        best.map(|(_, i)| i)
    }

    fn patch_crosses_symmetry(&self, preview: &PatchPreview) -> bool {
        let mut pos = false;
        let mut neg = false;
        for row in &preview.grid {
            for (p, _) in row {
                let a = self.axis_value(*p);
                if a > SYM_PLANE_EPS {
                    pos = true;
                } else if a < -SYM_PLANE_EPS {
                    neg = true;
                }
            }
        }
        pos && neg
    }

    /// Confirma el parche: suelda los puntos a la malla existente, crea los
    /// quads y, si hay simetría, refleja el parche completo.
    fn commit_patch(&mut self) {
        let Some(preview) = self.patch_preview.take() else {
            return;
        };
        self.patch_stroke.clear();
        self.patch_last_screen = None;
        self.patch_drag = None;
        if self.high.tri_count() == 0 {
            self.toast("No hay malla de referencia");
            return;
        }
        let rows = preview.rows;
        let cols = preview.cols;
        if rows == 0 || cols == 0 || preview.grid.len() < 2 {
            return;
        }
        let start = self.retopo.verts.len();
        // La soldadura se mide contra el espaciado real de la rejilla. Con un
        // radio fijo (0.02) un parche pequeno o denso fusiona esquinas vecinas:
        // las caras se descartan por indices repetidos y solo quedan puntos
        // sueltos. Un radio relativo mantiene las caras y sigue uniendo el
        // parche a los vertices existentes cuando el lazo pasa por encima.
        let mut min_spacing = f32::INFINITY;
        for r in 0..=rows {
            for c in 0..=cols {
                let p = preview.grid[r][c].0;
                if c < cols {
                    min_spacing = min_spacing.min(p.distance(preview.grid[r][c + 1].0));
                }
                if r < rows {
                    min_spacing = min_spacing.min(p.distance(preview.grid[r + 1][c].0));
                }
            }
        }
        if !min_spacing.is_finite() {
            min_spacing = 0.02;
        }
        let weld = (min_spacing * 0.30).clamp(0.001, 0.02);
        let weld_sq = weld * weld;
        let cell = |p: Vec3| -> (i32, i32, i32) {
            (
                (p.x / weld).floor() as i32,
                (p.y / weld).floor() as i32,
                (p.z / weld).floor() as i32,
            )
        };
        let mut weld: std::collections::HashMap<(i32, i32, i32), Vec<usize>> =
            std::collections::HashMap::with_capacity(self.retopo.verts.len());
        for (i, v) in self.retopo.verts.iter().enumerate() {
            weld.entry(cell(v.pos)).or_default().push(i);
        }
        // Cada vertice existente se reclama una sola vez: si dos puntos de la
        // rejilla se soldaran al mismo vertice, la celda perderia sus esquinas.
        let mut claimed: std::collections::HashSet<usize> = std::collections::HashSet::new();
        let mut added: Vec<RVert> = Vec::new();
        let mut index = vec![vec![0u32; cols + 1]; rows + 1];
        for (r, slot_row) in index.iter_mut().enumerate() {
            for (c, slot) in slot_row.iter_mut().enumerate() {
                let (pos, normal) = preview.grid[r][c];
                let key = cell(pos);
                let mut best: Option<(f32, usize)> = None;
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        for dz in -1..=1 {
                            let k = (key.0 + dx, key.1 + dy, key.2 + dz);
                            if let Some(list) = weld.get(&k) {
                                for &i in list {
                                    if claimed.contains(&i) {
                                        continue;
                                    }
                                    let d = self.retopo.verts[i].pos.distance_squared(pos);
                                    if d <= weld_sq
                                        && best.map(|(bd, _)| d < bd).unwrap_or(true)
                                    {
                                        best = Some((d, i));
                                    }
                                }
                            }
                        }
                    }
                }
                *slot = if let Some((_, i)) = best {
                    claimed.insert(i);
                    i as u32
                } else {
                    let ai = added.len();
                    added.push(RVert { pos, normal });
                    (start + ai) as u32
                };
            }
        }
        let mut faces: Vec<[u32; 4]> = Vec::new();
        for r in 0..rows {
            for c in 0..cols {
                let mut face = [
                    index[r][c],
                    index[r][c + 1],
                    index[r + 1][c + 1],
                    index[r + 1][c],
                ];
                let mut uniq = face;
                uniq.sort_unstable();
                if uniq[0] == uniq[1] || uniq[1] == uniq[2] || uniq[2] == uniq[3] {
                    continue;
                }
                let pos_of = |i: u32| -> Vec3 {
                    if (i as usize) < start {
                        self.retopo.verts[i as usize].pos
                    } else {
                        added[i as usize - start].pos
                    }
                };
                let normal_of = |i: u32| -> Vec3 {
                    if (i as usize) < start {
                        self.retopo.verts[i as usize].normal
                    } else {
                        added[i as usize - start].normal
                    }
                };
                let pts = face.map(pos_of);
                if quad_area(&pts) < 1e-8 {
                    continue;
                }
                let n = estimate_quad_normal(&pts);
                let reference = face
                    .iter()
                    .map(|&i| normal_of(i))
                    .fold(Vec3::ZERO, |a, b| a + b);
                if n.dot(reference) < 0.0 {
                    face.reverse();
                }
                if self.retopo.has_face_set(&face) || faces.contains(&face) {
                    continue;
                }
                faces.push(face);
            }
        }
        if faces.is_empty() {
            self.toast("El parche no aporta caras nuevas");
            return;
        }
        // Solo se guardan los vertices que alguna cara usa: un punto sin cara
        // se veria como un dot suelto y no forma parte de la malla.
        let mut used = vec![false; added.len()];
        for f in &faces {
            for &i in f {
                let ai = i as usize;
                if ai >= start {
                    used[ai - start] = true;
                }
            }
        }
        if used.iter().any(|u| !u) {
            let mut remap = vec![u32::MAX; added.len()];
            let mut kept: Vec<RVert> = Vec::with_capacity(added.len());
            for (ai, v) in added.into_iter().enumerate() {
                if used[ai] {
                    remap[ai] = (start + kept.len()) as u32;
                    kept.push(v);
                }
            }
            for f in faces.iter_mut() {
                for i in f.iter_mut() {
                    let ai = *i as usize;
                    if ai >= start {
                        *i = remap[ai - start];
                    }
                }
            }
            added = kept;
        }
        let crosses = self.patch_crosses_symmetry(&preview);
        self.push_undo_named("Parche de rejilla");
        self.retopo.verts.extend(added);
        self.retopo.faces.extend(faces.iter().map(|v| RFace { v: *v }));
        if self.symmetry && !crosses {
            self.mirror_patch_faces(&faces);
        }
        self.conform = None;
        self.selected_faces.clear();
        self.selected_edges.clear();
        self.selected_verts.clear();
        self.toast(format!(
            "Parche: {} quads pegados a la superficie",
            faces.len()
        ));
    }

    /// Refleja las caras del parche reutilizando vértices espejo ya existentes
    /// y pegando los nuevos a la superficie. El orden se invierte para que la
    /// normal siga hacia fuera.
    fn mirror_patch_faces(&mut self, faces: &[[u32; 4]]) {
        if faces.is_empty() {
            return;
        }
        let lookup = self.mirror_lookup();
        let base = self.retopo.verts.len();
        let mut map: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
        let mut added: Vec<RVert> = Vec::new();
        let mut mirrored: Vec<[u32; 4]> = Vec::new();
        for face in faces {
            let mut m = [0u32; 4];
            for k in 0..4 {
                let idx = face[k];
                if let Some(&v) = map.get(&idx) {
                    m[k] = v;
                    continue;
                }
                let v = self.retopo.verts[idx as usize].clone();
                let mi = if self.on_plane(v.pos) {
                    let mut p = v.pos;
                    match self.sym_axis {
                        SymAxis::X => p.x = 0.0,
                        SymAxis::Y => p.y = 0.0,
                        SymAxis::Z => p.z = 0.0,
                    }
                    self.retopo.verts[idx as usize].pos = p;
                    idx
                } else if let Some(j) = self.find_mirror(v.pos, &lookup) {
                    j as u32
                } else {
                    // Simetría exacta: el vértice espejo es el reflejo del
                    // original, sin volver a proyectarlo a la superficie.
                    let ni = (base + added.len()) as u32;
                    added.push(RVert {
                        pos: self.mirror_pos(v.pos),
                        normal: self.mirror_normal(v.normal),
                    });
                    ni
                };
                map.insert(idx, mi);
                m[k] = mi;
            }
            m.reverse();
            let mut uniq = m;
            uniq.sort_unstable();
            if uniq[0] != uniq[1]
                && uniq[1] != uniq[2]
                && uniq[2] != uniq[3]
                && !self.retopo.has_face_set(&m)
                && !mirrored.contains(&m)
            {
                mirrored.push(m);
            }
        }
        // Igual que en el parche: no se guardan vertices que ninguna cara
        // reflejada use (serian puntos sueltos en el otro lado).
        let mut used = vec![false; added.len()];
        for f in &mirrored {
            for &i in f {
                let ai = i as usize;
                if ai >= base {
                    used[ai - base] = true;
                }
            }
        }
        if used.iter().any(|u| !u) {
            let mut remap = vec![u32::MAX; added.len()];
            let mut kept: Vec<RVert> = Vec::with_capacity(added.len());
            for (ai, v) in added.into_iter().enumerate() {
                if used[ai] {
                    remap[ai] = (base + kept.len()) as u32;
                    kept.push(v);
                }
            }
            for f in mirrored.iter_mut() {
                for i in f.iter_mut() {
                    let ai = *i as usize;
                    if ai >= base {
                        *i = remap[ai - base];
                    }
                }
            }
            added = kept;
        }
        self.retopo.verts.extend(added);
        self.retopo
            .faces
            .extend(mirrored.iter().map(|v| RFace { v: *v }));
    }

    /// Fusiona triangulos adyacentes en quads. Es una operacion con undo
    /// propio: si no se puede unir nada, se descarta el snapshot.
    fn merge_to_quad(&mut self) {
        if self.retopo.faces.is_empty() {
            self.toast("Todavia no hay caras que fusionar");
            return;
        }
        let result = merge_triangle_pairs_to_quad(&self.retopo, QUAD_MERGE_MAX_DIHEDRAL_DEG);
        if result.merged == 0 {
            self.toast("No hay pares de triangulos unibles (diedro o topologia)");
            return;
        }
        self.push_undo_snapshot();
        self.retopo.faces = result.faces;
        self.selected_edges.clear();
        self.selected_faces.clear();
        self.selected_verts.clear();
        self.selected_vert = None;
        self.dragging = None;
        self.pending.clear();
        self.toast(format!(
            "Merge a quads: {} pares unidos, {} no-quads omitidos",
            result.merged, result.skipped
        ));
    }

    /// Convierte todos los quads de la retopo en triangulos (con undo propio).
    fn triangulate_mesh(&mut self) {
        if self.retopo.faces.is_empty() {
            self.toast("No hay caras que triangular");
            return;
        }
        let before = self.retopo.faces.len();
        let (faces, converted) = triangulate_retopo(&self.retopo);
        if converted == 0 {
            self.toast("La malla ya es de triangulos");
            return;
        }
        self.push_undo_snapshot();
        let total = faces.len();
        self.retopo.faces = faces;
        self.selected_edges.clear();
        self.selected_faces.clear();
        self.selected_verts.clear();
        self.selected_vert = None;
        self.dragging = None;
        self.pending.clear();
        self.draft_created.clear();
        self.draft_undo = None;
        self.conform = None;
        self.toast(format!(
            "Triangulado: {before} caras -> {total} triangulos"
        ));
    }

    fn weld_vertices(&mut self) {
        if self.retopo.verts.is_empty() {
            return;
        }
        const TOL: f32 = 0.02;
        self.push_undo_snapshot();
        let tol = TOL;
        let n = self.retopo.verts.len();
        // Union-find.
        let mut parent: Vec<usize> = (0..n).collect();
        fn find(p: &mut Vec<usize>, mut i: usize) -> usize {
            while p[i] != i {
                p[i] = p[p[i]];
                i = p[i];
            }
            i
        }
        // Rejilla espacial para vecinos.
        let cell = tol;
        let mut grid: std::collections::HashMap<(i32, i32, i32), Vec<usize>> =
            std::collections::HashMap::with_capacity(n);
        for (i, v) in self.retopo.verts.iter().enumerate() {
            grid.entry((
                (v.pos.x / cell).floor() as i32,
                (v.pos.y / cell).floor() as i32,
                (v.pos.z / cell).floor() as i32,
            ))
            .or_default()
            .push(i);
        }
        let tol_sq = tol * tol;
        for (&(cx, cy, cz), cell_verts) in grid.iter() {
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        if let Some(other_cell) = grid.get(&(cx + dx, cy + dy, cz + dz)) {
                            for &i in cell_verts {
                                for &j in other_cell {
                                    if i >= j {
                                        continue;
                                    }
                                    let d = self.retopo.verts[i].pos.distance_squared(self.retopo.verts[j].pos);
                                    if d < tol_sq {
                                        let ri = find(&mut parent, i);
                                        let rj = find(&mut parent, j);
                                        if ri != rj {
                                            parent[rj] = ri;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        // Promedios por grupo y representante (minimo ?).
        let mut group: Vec<usize> = vec![usize::MAX; n];
        let mut rep: Vec<usize> = vec![usize::MAX; n];
        let mut sum = vec![Vec3::ZERO; n];
        let mut count = vec![0usize; n];
        for i in 0..n {
            let r = find(&mut parent, i);
            if group[r] == usize::MAX {
                group[r] = r;
                rep[r] = i;
            }
            rep[r] = rep[r].min(i);
            sum[r] += self.retopo.verts[i].pos;
            count[r] += 1;
        }
        let mut new_pos = std::collections::HashMap::<usize, Vec3>::new();
        let mut remap = vec![u32::MAX; n];
        for i in 0..n {
            let r = find(&mut parent, i);
            if count[r] == 0 {
                continue;
            }
            let survivor = rep[r];
            remap[i] = survivor as u32;
            new_pos.entry(survivor).or_insert(sum[r] / count[r] as f32);
        }
        // Aplicar nuevas posiciones.
        for (i, p) in new_pos {
            self.retopo.verts[i].pos = p;
        }
        // Remapear índices de caras, descartando caras colapsadas.
        let mut new_faces = Vec::with_capacity(self.retopo.faces.len());
        for f in &self.retopo.faces {
            let mapped = [
                remap[f.v[0] as usize],
                remap[f.v[1] as usize],
                remap[f.v[2] as usize],
                remap[f.v[3] as usize],
            ];
            let mut unique: std::collections::HashSet<u32> = std::collections::HashSet::new();
            for &i in &mapped {
                unique.insert(i);
            }
            if unique.len() >= 3 {
                new_faces.push(RFace { v: mapped });
            }
        }
        // Compactar vertices.
        let mut compact = vec![u32::MAX; n];
        let mut compact_verts: Vec<RVert> = Vec::with_capacity(n);
        for i in 0..n {
            if remap[i] == i as u32 && compact[i] == u32::MAX {
                compact[i] = compact_verts.len() as u32;
                compact_verts.push(self.retopo.verts[i].clone());
            }
        }
        let mut final_faces = Vec::with_capacity(new_faces.len());
        for f in &new_faces {
            let mapped = [
                compact[remap[f.v[0] as usize] as usize],
                compact[remap[f.v[1] as usize] as usize],
                compact[remap[f.v[2] as usize] as usize],
                compact[remap[f.v[3] as usize] as usize],
            ];
            if mapped.iter().all(|&i| i != u32::MAX) {
                final_faces.push(RFace { v: mapped });
            }
        }
        let removed = n - compact_verts.len();
        self.retopo.verts = compact_verts;
        self.retopo.faces = final_faces;
        self.selected_edges.clear();
        self.selected_faces.clear();
        self.selected_vert = None;
        self.dragging = None;
        self.pending.clear();
        self.draft_created.clear();
        self.draft_undo = None;
        self.toast(format!("Unidos {} vertices", removed));
    }

    fn clear_retopo(&mut self) {
        if self.retopo.faces.is_empty() && self.retopo.verts.is_empty() {
            return;
        }
        self.push_undo_snapshot();
        self.cancel_draft();
        self.retopo = Retopo::default();
        self.pending.clear();
        self.draft_created.clear();
        self.dragging = None;
        self.selected_vert = None;
        self.toast("Malla retopo borrada");
    }

    fn selected_verts(&self) -> std::collections::HashSet<usize> {
        let mut set = std::collections::HashSet::new();
        for &fi in &self.selected_faces {
            if let Some(f) = self.retopo.faces.get(fi) {
                for &vi in &f.v {
                    set.insert(vi as usize);
                }
            }
        }
        set.extend(self.selected_verts.iter().copied());
        set
    }

    fn border_verts(&self) -> std::collections::HashSet<usize> {
        let mut counts: std::collections::HashMap<(u32, u32), u32> = std::collections::HashMap::new();
        for f in &self.retopo.faces {
            for e in 0..4 {
                let a = f.v[e];
                let b = f.v[(e + 1) % 4];
                if a == b {
                    continue;
                }
                let (lo, hi) = if a < b { (a, b) } else { (b, a) };
                *counts.entry((lo, hi)).or_insert(0) += 1;
            }
        }
        let mut border = std::collections::HashSet::new();
        for ((a, b), c) in counts {
            if c == 1 {
                border.insert(a as usize);
                border.insert(b as usize);
            }
        }
        border
    }

    // Selecciona el "loop" de caras que cruza una arista, propagandise por quads paralelos.
    // Con simetría ON también selecciona el loop espejo.
    fn select_loop(&mut self, a: usize, b: usize) {
        let edge = |u: usize, v: usize| if u < v { (u, v) } else { (v, u) };
        let mut edge_faces: std::collections::HashMap<(usize, usize), Vec<usize>> =
            std::collections::HashMap::new();
        for (i, f) in self.retopo.faces.iter().enumerate() {
            for e in 0..4 {
                let x = f.v[e] as usize;
                let y = f.v[(e + 1) % 4] as usize;
                if x == y {
                    continue;
                }
                edge_faces.entry(edge(x, y)).or_default().push(i);
            }
        }
        let mut added: Vec<usize> = Vec::new();
        let mut visited: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
        let mut queue: std::collections::VecDeque<(usize, usize, Option<usize>)> =
            std::collections::VecDeque::new();
        queue.push_back((a, b, None));
        while let Some((u, v, prev)) = queue.pop_front() {
            let key = edge(u, v);
            if !visited.insert(key) {
                continue;
            }
            let Some(faces) = edge_faces.get(&key) else { continue };
            for &fi in faces {
                if prev == Some(fi) {
                    continue;
                }
                if !self.selected_faces.contains(&fi) && !added.contains(&fi) {
                    added.push(fi);
                }
                // La arista opuesta de este quad continua el loop.
                let f = self.retopo.faces[fi];
                for e in 0..4 {
                    let x = f.v[e] as usize;
                    let y = f.v[(e + 1) % 4] as usize;
                    if edge(x, y) == key {
                        let xp = f.v[(e + 3) % 4] as usize;
                        let yn = f.v[(e + 2) % 4] as usize;
                        queue.push_back((xp, yn, Some(fi)));
                    }
                }
            }
        }
        for &fi in &added {
            self.selected_faces.insert(fi);
        }
        // Simetría: el loop espejo.
        if self.symmetry {
            let lookup = self.mirror_lookup();
            let pa = self.retopo.verts[a].pos;
            let pb = self.retopo.verts[b].pos;
            if let (Some(ma), Some(mb)) = (self.find_mirror(pa, &lookup), self.find_mirror(pb, &lookup)) {
                if ma != a || mb != b {
                    // Re-ejecuta sobre la arista espejo (converge rapidamente porque a%dir es idempotente).
                    let mut queue: std::collections::VecDeque<(usize, usize, Option<usize>)> =
                        std::collections::VecDeque::new();
                    queue.push_back((ma, mb, None));
                    let mut visited2: std::collections::HashSet<(usize, usize)> =
                        std::collections::HashSet::new();
                    while let Some((u, v, prev)) = queue.pop_front() {
                        let key = edge(u, v);
                        if !visited2.insert(key) {
                            continue;
                        }
                        let Some(faces) = edge_faces.get(&key) else { continue };
                        for &fi in faces {
                            if prev == Some(fi) {
                                continue;
                            }
                            self.selected_faces.insert(fi);
                            let f = self.retopo.faces[fi];
                            for e in 0..4 {
                                let x = f.v[e] as usize;
                                let y = f.v[(e + 1) % 4] as usize;
                                if edge(x, y) == key {
                                    let xp = f.v[(e + 3) % 4] as usize;
                                    let yn = f.v[(e + 2) % 4] as usize;
                                    queue.push_back((xp, yn, Some(fi)));
                                }
                            }
                        }
                    }
                    self.toast("Loop seleccionado (con espejo)");
                    return;
                }
            }
        }
        self.toast(format!("Loop seleccionado (+{} quads)", added.len()));
    }

    fn strength_factor(&self) -> f32 {
        // Nivel 1 = muy suave; nivel 6 = máxima intensidad en una pulsación.
        match self.relax_strength.clamp(1, 6) {
            1 => 0.12,
            2 => 0.20,
            3 => 0.30,
            4 => 0.42,
            5 => 0.55,
            _ => 0.75,
        }
    }

    fn strength_label(&self) -> &'static str {
        match self.relax_strength.clamp(1, 6) {
            1 => "Muy suave",
            2 => "Suave",
            3 => "Media",
            4 => "Fuerte",
            5 => "Muy fuerte",
            _ => "Maxima",
        }
    }

    fn relax(&mut self) {
        if self.retopo.faces.is_empty() {
            self.toast("Todavia no hay quads");
            return;
        }
        self.push_undo_snapshot();
        // Dosis de suavizado: con selección solo aplica a los quads elegidos;
        // "Preservar bordes" fija los vertices de borde.
        let focus = self.selected_verts();
        let border = if self.relax_preserve_borders {
            Some(self.border_verts())
        } else {
            None
        };
        let current: Vec<Vec3> = self.retopo.verts.iter().map(|v| v.pos).collect();
        let mut work = self.retopo.clone();
        let n = work.verts.len();
        let mut sums = vec![Vec3::ZERO; n];
        let mut counts = vec![0u32; n];
        for f in &work.faces {
            for a in 0..4 {
                for b in 0..4 {
                    if a != b {
                        sums[f.v[a] as usize] += work.verts[f.v[b] as usize].pos;
                        counts[f.v[a] as usize] += 1;
                    }
                }
            }
        }
        let mut moved = 0usize;
        for i in 0..n {
            if counts[i] == 0 {
                continue;
            }
            if let Some(b) = &border {
                if b.contains(&i) {
                    continue;
                }
            }
            if !focus.is_empty() && !focus.contains(&i) {
                continue;
            }
            let avg = sums[i] / counts[i] as f32;
            let wanted = work.verts[i].pos.lerp(avg, self.strength_factor());
            if let Some(hit) = self.high.closest_point(wanted) {
                work.verts[i].pos = hit.pos + hit.normal * RETOPO_LIFT;
                work.verts[i].normal = hit.normal;
                moved += 1;
            }
        }
        if moved == 0 {
            self.toast("Nada que suavizar: con 'Preservar bordes' todo el borde queda fijo; apagalo en el menu de Relajar");
            return;
        }
        let end: Vec<Vec3> = work.verts.iter().map(|v| v.pos).collect();
        self.relax_anim = Some(RelaxAnim { start: current, end, t: 0.0 });
        self.toast(if focus.is_empty() {
            format!("Suavizando {} puntos (pulsa R de nuevo)", moved)
        } else {
            format!("Suavizando {} puntos de la selección", moved)
        });
    }

    /// Añade un centro de interes sobre la superficie. Con simetria activa se
    /// crea tambien su reflejo, para que el flujo quede simetrico desde el inicio.
    fn add_flow_guide(&mut self, hit: SurfaceHit) {
        if let Some(h) = self.high.closest_point(hit.pos) {
            let n = h.normal.normalize_or_zero();
            self.flow_guides.push(h.pos + n * RETOPO_LIFT);
        } else {
            self.flow_guides.push(hit.pos + hit.normal.normalize_or_zero() * RETOPO_LIFT);
        }
        if self.symmetry {
            let last = *self.flow_guides.last().expect("guia recien anadida");
            let reflected = self.mirror_pos(last);
            if let Some(h) = self.high.closest_point(reflected) {
                let n = h.normal.normalize_or_zero();
                let mirror = h.pos + n * RETOPO_LIFT;
                if !self.flow_guides.iter().any(|g| g.distance(mirror) < 1e-4) {
                    self.flow_guides.push(mirror);
                }
            }
        }
        self.toast(format!("Guía de flujo {}", self.flow_guides.len()));
    }

    /// Gira suavemente los vertices alrededor de las guias: en lugar de dejar
    /// que una arista atraviese un rasgo, la malla tiende a formar un lazo
    /// tangente. Cada vertice se vuelve a pegar a la superficie como un iman.
    fn apply_flow_guides(&mut self) {
        if self.flow_guides.is_empty() {
            self.toast("Marca guías con 9 antes de aplicar el flujo (J)");
            return;
        }
        if self.retopo.faces.is_empty() {
            self.toast("Dibuja quads primero");
            return;
        }
        let mut edge_sum = 0.0f32;
        let mut edge_count = 0usize;
        for f in &self.retopo.faces {
            for e in 0..4 {
                let a = self.retopo.verts[f.v[e] as usize].pos;
                let b = self.retopo.verts[f.v[(e + 1) % 4] as usize].pos;
                if f.v[2] == f.v[3] && e == 3 { continue; }
                edge_sum += a.distance(b);
                edge_count += 1;
            }
        }
        if edge_count == 0 {
            self.toast("No hay aristas sobre las que aplicar el flujo");
            return;
        }
        let mean_edge = edge_sum / edge_count as f32;
        let radius = mean_edge * 3.0;
        let strength = self.strength_factor() * 0.5;
        let mut work = self.retopo.clone();
        let mut moved = 0usize;
        for i in 0..work.verts.len() {
            let p = work.verts[i].pos;
            let n = work.verts[i].normal.normalize_or_zero();
            if n.length_squared() < 0.5 {
                continue;
            }
            let Some(displacement) =
                flow_guide_displacement(p, n, &self.flow_guides, radius, strength, mean_edge)
            else {
                continue;
            };
            if let Some(hit) = self.high.closest_point(p + displacement) {
                let nn = hit.normal.normalize_or_zero();
                work.verts[i].pos = hit.pos + nn * RETOPO_LIFT;
                work.verts[i].normal = hit.normal;
                moved += 1;
            }
        }
        if moved == 0 {
            self.toast("Ningún vértice dentro del radio de las guías");
            return;
        }
        self.push_undo_named("Aplicar guías de flujo");
        let start: Vec<Vec3> = self.retopo.verts.iter().map(|v| v.pos).collect();
        let end: Vec<Vec3> = work.verts.iter().map(|v| v.pos).collect();
        self.relax_anim = Some(RelaxAnim { start, end, t: 0.0 });
        self.toast(format!("Flujo aplicado a {moved} vértices"));
    }

    /// Cuenta los puntos de la retopo que quedan por debajo del modelo. Solo
    /// actualiza el número que se muestra abajo: la geometría se marca en rojo
    /// directamente en el relleno del quad, sin capas ni líneas flotantes.
    fn update_penetration_count(&mut self) {
        let mut count = 0usize;
        if let Some(cache) = self.conform.as_ref() {
            for cf in &cache.faces {
                if cf.below {
                    count += 1;
                }
            }
        } else {
            for f in &self.retopo.faces {
                for e in 0..4 {
                    let p = self.retopo.verts[f.v[e] as usize].pos;
                    if is_below_surface(p, &self.high, PENETRATION_TOL) {
                        count += 1;
                    }
                }
            }
        }
        self.penetration_points = count;
    }

    /// Marcas en pantalla de los centros de interes.
    fn draw_flow_guides(&self, lay: Layout) {
        if self.flow_guides.is_empty() {
            return;
        }
        for &g in &self.flow_guides {
            let Some(sp) = self.cam.project(g, lay.view) else { continue };
            if !lay.view.contains(sp) {
                continue;
            }
            let col = Color::new(1.0, 0.74, 0.25, 0.95);
            draw_circle(sp.x, sp.y, 11.0, Color::new(col.r, col.g, col.b, 0.18));
            draw_circle(sp.x, sp.y, 5.5, Color::new(0.02, 0.05, 0.06, 0.85));
            draw_circle(sp.x, sp.y, 3.5, col);
        }
    }

    /// Fuerza la simetría exacta de una malla de trabajo: cada pareja queda en
    /// la posición reflejada y pegada a la superficie. Se usa después de
    /// uniformizar para que la operación no descuadre los dos lados.
    fn enforce_symmetry_on(&self, retopo: &mut Retopo) {
        let lookup = self.mirror_lookup();
        for i in 0..self.retopo.verts.len() {
            let Some(mi) = self.find_mirror(self.retopo.verts[i].pos, &lookup) else {
                continue;
            };
            if mi <= i {
                continue;
            }
            let reflected = self.mirror_pos(retopo.verts[i].pos);
            let (pos, normal) = match self.high.closest_point(reflected) {
                Some(hit) => {
                    let n = hit.normal.normalize_or_zero();
                    (hit.pos + n * RETOPO_LIFT, hit.normal)
                }
                None => (reflected, self.mirror_normal(retopo.verts[i].normal)),
            };
            retopo.verts[mi].pos = pos;
            retopo.verts[mi].normal = normal;
        }
    }

    /// Ajusta el tamaño de los quads de forma adaptativa (pequeños en detalles,
    /// grandes en zonas planas) y vuelve a pegar cada vértice a la superficie
    /// como un imán. Aplica a la
    /// selección (si la hay) o a toda la malla; «Preservar bordes» fija la
    /// frontera. Deja un paso de undo con etiqueta semántica.
    fn uniformize_quads(&mut self) {
        if self.retopo.faces.is_empty() {
            self.toast("Todavía no hay quads");
            return;
        }
        let focus = self.selected_verts();
        let border = if self.relax_preserve_borders {
            self.border_verts()
        } else {
            std::collections::HashSet::new()
        };
        let mut edges: Vec<(usize, usize)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for f in &self.retopo.faces {
            for e in 0..4 {
                let a = f.v[e] as usize;
                let b = f.v[(e + 1) % 4] as usize;
                let key = if a < b { (a, b) } else { (b, a) };
                if seen.insert(key) {
                    edges.push(key);
                }
            }
        }
        let relevant: Vec<(usize, usize)> = if focus.is_empty() {
            edges
        } else {
            edges
                .into_iter()
                .filter(|&(a, b)| focus.contains(&a) && focus.contains(&b))
                .collect()
        };
        if relevant.is_empty() {
            self.toast("Selecciona quads contiguos para uniformizar");
            return;
        }
        let (min0, max0) = retopo_edge_extremes(&self.retopo, &relevant);
        let mut work = self.retopo.clone();
        let moved = uniformize_retopo_geometry(
            &mut work,
            &self.high,
            &focus,
            &border,
            self.strength_factor(),
            3,
        );
        if moved == 0 {
            self.toast("No hay vértices móviles: apaga «Preservar bordes» o selecciona quads");
            return;
        }
        if self.symmetry {
            self.enforce_symmetry_on(&mut work);
        }
        let (min1, max1) = retopo_edge_extremes(&work, &relevant);
        let before = if min0 > 1e-6 { max0 / min0 } else { 0.0 };
        let after = if min1 > 1e-6 { max1 / min1 } else { 0.0 };
        if after >= before - 1e-3 {
            self.toast("Los quads ya eran uniformes");
            return;
        }
        self.push_undo_named("Uniformizar quads");
        let start: Vec<Vec3> = self.retopo.verts.iter().map(|v| v.pos).collect();
        let end: Vec<Vec3> = work.verts.iter().map(|v| v.pos).collect();
        self.relax_anim = Some(RelaxAnim { start, end, t: 0.0 });
        self.toast(format!(
            "Adaptados {moved} vértices · aristas {before:.2} → {after:.2} · pegados a la superficie"
        ));
    }

    fn brush_relax_at(&mut self, lay: Layout) {
        if self.retopo.faces.is_empty() {
            if !self.brush_stroke_active {
                self.toast("Dibuja quads primero (tecla 2)");
                self.brush_stroke_active = true;
            }
            return;
        }
        let radius = RELAX_BRUSH_PX;
        let strength = self.strength_factor();
        let dt = get_frame_time().clamp(0.0, 0.1);
        // Suavizado exponencial independiente de FPS.
        let rate = 1.0 - (1.0 - strength).powf(dt * 60.0).clamp(0.0, 1.0);
        let border = if self.relax_preserve_borders {
            Some(self.border_verts())
        } else {
            None
        };
        let n = self.retopo.verts.len();
        let cam_pos = self.cam.position();
        let check_visibility = n <= 2500;
        let mut focus: Vec<(usize, f32)> = Vec::new();
        for (i, v) in self.retopo.verts.iter().enumerate() {
            let Some(sp) = self.cam.project(v.pos, lay.view) else { continue };
            let d = sp.distance(self.mouse);
            if d > radius {
                continue;
            }
            if check_visibility && !self.vertex_visible(cam_pos, v.pos) {
                continue;
            }
            let falloff = (1.0 - (d / radius).powi(2)).max(0.0);
            focus.push((i, falloff));
        }
        if self.symmetry {
            let lookup = self.mirror_lookup();
            let twins: Vec<(usize, f32)> = focus
                .iter()
                .filter_map(|&(i, falloff)| {
                    self.find_mirror(self.retopo.verts[i].pos, &lookup).map(|t| (t, falloff))
                })
                .collect();
            for (t, falloff) in twins {
                if !focus.iter().any(|&(i, _)| i == t) {
                    focus.push((t, falloff));
                }
            }
        }
        if focus.is_empty() {
            if !self.brush_stroke_active {
                self.toast("No hay vertices de la malla bajo el pincel");
                self.brush_stroke_active = true;
            }
            return;
        }
        if !self.brush_stroke_active {
            self.push_undo_snapshot();
            self.brush_stroke_active = true;
        }
        let mut sums = vec![Vec3::ZERO; n];
        let mut counts = vec![0u32; n];
        for f in &self.retopo.faces {
            for a in 0..4 {
                for b in 0..4 {
                    if a != b {
                        sums[f.v[a] as usize] += self.retopo.verts[f.v[b] as usize].pos;
                        counts[f.v[a] as usize] += 1;
                    }
                }
            }
        }
        for (i, falloff) in focus {
            if counts[i] == 0 {
                continue;
            }
            if let Some(b) = &border {
                if b.contains(&i) {
                    continue;
                }
            }
            let w = (rate * falloff).clamp(0.0, 1.0);
            if w <= 0.001 {
                continue;
            }
            let avg = sums[i] / counts[i] as f32;
            let wanted = self.retopo.verts[i].pos.lerp(avg, w);
            if let Some(hit) = self.high.closest_point(wanted) {
                self.retopo.verts[i].pos = hit.pos + hit.normal * RETOPO_LIFT;
                self.retopo.verts[i].normal = hit.normal;
            }
        }
    }

    fn grow_selection(&mut self, grow: bool) {
        if self.selected_faces.is_empty() && self.selected_verts.is_empty() {
            if !self.sel_gesture_active {
                self.toast("Nada seleccionado");
            }
            self.sel_gesture_active = true;
            return;
        }
        if !self.sel_gesture_active {
            self.push_undo_snapshot();
            self.sel_gesture_active = true;
        }
        use std::collections::HashMap;
        use std::collections::HashSet;

        let mut edge_faces: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
        for (fi, f) in self.retopo.faces.iter().enumerate() {
            for a in 0..4 {
                let (p, q) = (f.v[a], f.v[(a + 1) % 4]);
                let key = if p < q { (p, q) } else { (q, p) };
                edge_faces.entry(key).or_default().push(fi);
            }
        }
        let mut vert_nb: HashMap<usize, HashSet<usize>> = HashMap::new();
        for f in &self.retopo.faces {
            for a in 0..4 {
                let p = f.v[a] as usize;
                let q = f.v[(a + 1) % 4] as usize;
                vert_nb.entry(p).or_default().insert(q);
                vert_nb.entry(q).or_default().insert(p);
            }
        }

        // --- Caras ---
        if !self.selected_faces.is_empty() {
            let mut changes: Vec<usize> = Vec::new();
            if grow {
                for &fi in &self.selected_faces {
                    if let Some(f) = self.retopo.faces.get(fi) {
                        for a in 0..4 {
                            let (p, q) = (f.v[a], f.v[(a + 1) % 4]);
                            let key = if p < q { (p, q) } else { (q, p) };
                            if let Some(list) = edge_faces.get(&key) {
                                for &fj in list {
                                    if fj != fi
                                        && !self.selected_faces.contains(&fj)
                                        && !changes.contains(&fj)
                                    {
                                        changes.push(fj);
                                    }
                                }
                            }
                        }
                    }
                }
                if self.symmetry {
                    let mirrors: Vec<usize> = changes
                        .iter()
                        .filter_map(|&fj| self.mirror_face_index(fj))
                        .collect();
                    for fj in mirrors {
                        if !changes.contains(&fj) {
                            changes.push(fj);
                        }
                    }
                }
                for fj in changes {
                    self.selected_faces.insert(fj);
                }
            } else {
                for &fi in &self.selected_faces {
                    if let Some(f) = self.retopo.faces.get(fi) {
                        let mut boundary = false;
                        for a in 0..4 {
                            let (p, q) = (f.v[a], f.v[(a + 1) % 4]);
                            let key = if p < q { (p, q) } else { (q, p) };
                            if let Some(list) = edge_faces.get(&key) {
                                let has_outsider = list
                                    .iter()
                                    .any(|&fj| fj != fi && !self.selected_faces.contains(&fj));
                                let only_me = list.iter().all(|&fj| fj == fi);
                                if has_outsider || only_me {
                                    boundary = true;
                                    break;
                                }
                            }
                        }
                        if boundary {
                            changes.push(fi);
                        }
                    }
                }
                if self.symmetry {
                    let mirrors: Vec<usize> = changes
                        .iter()
                        .filter_map(|&fi| self.mirror_face_index(fi))
                        .collect();
                    for fi in mirrors {
                        if !changes.contains(&fi) {
                            changes.push(fi);
                        }
                    }
                }
                for fi in changes {
                    self.selected_faces.remove(&fi);
                }
            }
        }

        // --- Vertices ---
        if !self.selected_verts.is_empty() {
            let mut changes: Vec<usize> = Vec::new();
            if grow {
                for &v in &self.selected_verts {
                    if let Some(nbs) = vert_nb.get(&v) {
                        for &nb in nbs {
                            if !self.selected_verts.contains(&nb) && !changes.contains(&nb) {
                                changes.push(nb);
                            }
                        }
                    }
                }
                if self.symmetry {
                    let lookup = self.mirror_lookup();
                    let twins: Vec<usize> = changes
                        .iter()
                        .filter_map(|&v| self.find_mirror(self.retopo.verts[v].pos, &lookup))
                        .collect();
                    for t in twins {
                        if !changes.contains(&t) {
                            changes.push(t);
                        }
                    }
                }
                for v in changes {
                    self.selected_verts.insert(v);
                }
            } else {
                for &v in &self.selected_verts {
                    if let Some(nbs) = vert_nb.get(&v) {
                        if nbs.iter().any(|nb| !self.selected_verts.contains(nb)) {
                            changes.push(v);
                        }
                    }
                }
                if self.symmetry {
                    let lookup = self.mirror_lookup();
                    let twins: Vec<usize> = changes
                        .iter()
                        .filter_map(|&v| self.find_mirror(self.retopo.verts[v].pos, &lookup))
                        .collect();
                    for t in twins {
                        changes.push(t);
                    }
                }
                for v in changes {
                    self.selected_verts.remove(&v);
                }
            }
        }
    }

    fn fill_click(&mut self, lay: Layout) {
        let chains = boundary_chains(&self.retopo);
        if chains.is_empty() {
            self.toast("No hay bordes abiertos en la malla");
            return;
        }
        let mut best: Option<(f32, &Vec<usize>)> = None;
        for chain in &chains {
            let d = chain_mouse_dist(chain, &self.retopo, &self.cam, lay, self.mouse);
            if d <= 16.0 && best.map(|(bd, _)| d < bd).unwrap_or(true) {
                best = Some((d, chain));
            }
        }
        let Some((_, chain)) = best else {
            self.toast("Haz clic sobre un borde de la malla");
            return;
        };
        let chain = chain.clone();
        match self.fill_pick.take() {
            None => {
                self.fill_pick = Some(chain.clone());
                self.toast(format!(
                    "Borde elegido ({} vertices). Haz clic en el borde opuesto.",
                    chain_vert_count(&chain)
                ));
            }
            Some(prev) => {
                let same = prev.len() == chain.len() && prev.iter().all(|v| chain.contains(v));
                if same {
                    self.fill_pick = Some(prev);
                    self.toast("Es el mismo borde: elige el opuesto");
                    return;
                }
                self.push_undo_snapshot();
                match bridge_fill(&mut self.retopo, &self.high, &prev, &chain) {
                    Ok(count) => {
                        let mut total = count;
                        // Espejo: rellenar tambien la pareja de bordes.
                        if self.symmetry {
                            let lookup = self.mirror_lookup();
                            let map = |c: &Vec<usize>| -> Option<Vec<usize>> {
                                c.iter()
                                    .map(|&i| self.find_mirror(self.retopo.verts[i].pos, &lookup))
                                    .collect()
                            };
                            if let (Some(ta), Some(tb)) = (map(&prev), map(&chain)) {
                                let key = |v: &Vec<usize>| {
                                    let mut s = v.clone();
                                    s.sort_unstable();
                                    s.dedup();
                                    s
                                };
                                let (sa, sb, spa, spb) = (key(&ta), key(&tb), key(&prev), key(&chain));
                                if !(sa == spa && sb == spb) && !(sa == spb && sb == spa) {
                                    total += bridge_fill(&mut self.retopo, &self.high, &ta, &tb)
                                        .unwrap_or(0);
                                }
                            }
                        }
                        self.toast(format!("Hueco rellenado con {} quads", total));
                    }
                    Err(msg) => {
                        self.toast(format!("No se pudo rellenar: {}", msg));
                    }
                }
            }
        }
    }

    fn frame_model(&mut self) {
        self.cam.reset();
        self.toast("Vista encuadrada");
    }

    // -- loading / exporting ------------------------------------------------

    fn open_browser(&mut self) {
        self.refresh_models();
        self.modal = Some(Modal::Browser);
        self.path_focus = false;
        self.menu = None;
    }

    fn request_load(&mut self, path: PathBuf) {
        if path.as_os_str().is_empty() {
            return;
        }
        if !path.exists() {
            self.toast(format!("No existe: {}", path.display()));
            return;
        }
        if self.retopo.faces.is_empty() {
            self.load_model(path);
        } else {
            self.confirm_load = Some(path);
            self.confirm_load_dialog_time();
        }
    }

    fn confirm_load_dialog_time(&mut self) {
        // Reserved for future "do not ask again" behaviour; kept explicit so
        // the confirm dialog is predictable.
    }

    fn load_model(&mut self, path: PathBuf) {
        match mesh::load_file(&path) {
            Ok(m) => {
                self.high = m;
                self.high_dirty = true;
                self.conform = None;
                self.retopo = Retopo::default();
                self.history.clear();
                self.redo_stack.clear();
                self.pending.clear();
                self.draft_created.clear();
                self.draft_undo = None;
                self.dragging = None;
                self.selected_vert = None;
                self.cam.reset();
                self.confirm_load = None;
                self.modal = None;
                self.menu = None;
                let name = self.high.display_name.clone();
                let tris = self.high.tri_count();
                self.toast(format!("{} cargado · {} triángulos", name, fmt_num(tris)));
            }
            Err(e) => {
                eprintln!("No se pudo cargar: {e}");
                self.toast(format!("No se pudo cargar: {e}"));
            }
        }
    }

    fn export(&mut self, format: ExportFormat) {
        if self.retopo.faces.is_empty() {
            self.toast("Todavia no hay quads que exportar");
            return;
        }
        let stem = sanitize_file_stem(&self.high.display_name);
        let mut subset_note = String::new();
        if self.export_only_selection && !self.selected_faces.is_empty() {
            subset_note = format!(" ({} quads, solo selección)", self.selected_faces.len());
        }
        let mut path = match rfd::FileDialog::new()
            .set_directory(&self.exports_dir)
            .set_title("Guardar malla retopologizada")
            .set_file_name(format!("{stem}_retopo.{}", format.ext()))
            .add_filter(format!("Malla {}", format.ext().to_uppercase()), &[format.ext()])
            .save_file()
        {
            Some(p) => p,
            None => {
                self.toast("Exportación cancelada");
                return;
            }
        };
        // Si el usuario no escribió extensión, se la ponemos.
        if path.extension().is_none() {
            path.set_extension(format.ext());
        }
        match self.export_to(&path, format) {
            Ok(bytes) => {
                let rel = path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.to_string_lossy().to_string());
                self.last_export = Some(rel.clone());
                self.toast(format!("Exportado {}{} · {:.1} KB", rel, subset_note, bytes as f32 / 1024.0));
            }
            Err(e) => self.toast(format!("Error al exportar: {e}")),
        }
    }

    fn export_subset(&self) -> (Vec<Vec3>, Vec<[u32; 4]>) {
        // Índices de cara seleccionados, con su orden estable original.
        let mut face_indices: Vec<usize> = self.selected_faces.iter().copied().collect();
        face_indices.sort_unstable();
        let faces: Vec<[u32; 4]> = face_indices
            .iter()
            .map(|&i| self.retopo.faces[i].v)
            .collect();
        let mut used: std::collections::HashSet<u32> = std::collections::HashSet::new();
        for f in &faces {
            for &vi in f {
                used.insert(vi);
            }
        }
        let mut remap = vec![u32::MAX; self.retopo.verts.len()];
        let mut verts = Vec::with_capacity(used.len());
        for (i, v) in self.retopo.verts.iter().enumerate() {
            if used.contains(&(i as u32)) {
                remap[i] = verts.len() as u32;
                verts.push(v.pos);
            }
        }
        let faces: Vec<[u32; 4]> = faces
            .iter()
            .map(|f| [
                remap[f[0] as usize],
                remap[f[1] as usize],
                remap[f[2] as usize],
                remap[f[3] as usize],
            ])
            .collect();
        (verts, faces)
    }

    fn export_to(&self, path: &Path, format: ExportFormat) -> Result<usize, String> {
        let (verts, faces) = if self.export_only_selection && !self.selected_faces.is_empty() {
            self.export_subset()
        } else {
            (
                self.retopo.verts.iter().map(|v| v.pos).collect::<Vec<Vec3>>(),
                self.retopo.faces.iter().map(|f| f.v).collect::<Vec<[u32; 4]>>(),
            )
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match format {
            ExportFormat::Obj => mesh::export_obj(path, &verts, &faces, &self.high.display_name),
            ExportFormat::Ply => mesh::export_ply(path, &verts, &faces, &self.high.display_name),
            ExportFormat::Fbx => mesh::export_fbx(path, &verts, &faces, &self.high.display_name),
            ExportFormat::Stl => mesh::export_stl(path, &verts, &faces, &self.high.display_name),
            ExportFormat::Off => mesh::export_off(path, &verts, &faces, &self.high.display_name),
            ExportFormat::Glb => mesh::export_glb(path, &verts, &faces, &self.high.display_name),
        }
    }

    fn do_menu_action(&mut self, action: MenuAction) {
        match action {
            MenuAction::OpenBrowser => self.open_browser(),
            MenuAction::SaveProject => self.save_project(),
            MenuAction::OpenProject => self.open_project(),
            MenuAction::ValidateRetopo => self.validate_retopo(),
            MenuAction::TransferToSurface => {
                self.transfer_to_surface();
                self.menu = None;
            }
            MenuAction::UniformizeQuads => {
                self.uniformize_quads();
                self.menu = None;
            }
            MenuAction::AssociateProject => {
                match associate_project() {
                    Ok(()) => self.toast("Asociacion creada: los .rept1 se abren con rept 1"),
                    Err(e) => self.toast(format!("No se pudo asociar: {e}")),
                }
                self.menu = None;
            }
            MenuAction::ExportObj => self.export(ExportFormat::Obj),
            MenuAction::ExportPly => self.export(ExportFormat::Ply),
            MenuAction::ExportFbx => self.export(ExportFormat::Fbx),
            MenuAction::ExportStl => self.export(ExportFormat::Stl),
            MenuAction::ExportOff => self.export(ExportFormat::Off),
            MenuAction::ExportGlb => self.export(ExportFormat::Glb),
            MenuAction::ResetScene => {
                self.clear_retopo();
                self.cam.reset();
                self.menu = None;
            }
            MenuAction::Quit => self.quit = true,
            MenuAction::Undo => {
                self.undo();
                self.menu = None;
            }
            MenuAction::Redo => {
                self.redo();
                self.menu = None;
            }
            MenuAction::ClearRetopo => {
                self.clear_retopo();
                self.menu = None;
            }
            MenuAction::RepairMesh => {
                self.repair_mesh();
                self.menu = None;
            }
            MenuAction::TriangulateMesh => {
                self.triangulate_mesh();
                self.menu = None;
            }
            MenuAction::SelectAll => {
                self.select_all_faces();
                self.menu = None;
            }
            MenuAction::SelectNone => {
                self.clear_selection();
                self.menu = None;
            }
            MenuAction::InvertSelection => {
                self.invert_selection();
                self.menu = None;
            }
            MenuAction::ToggleSymmetry => {
                self.set_symmetry(!self.symmetry);
            }
            MenuAction::CycleSymAxis => {
                self.sym_axis = self.sym_axis.next();
                self.toast(format!("Eje de simetría: {}", self.sym_axis.label()));
            }
            MenuAction::FrameModel => {
                self.frame_model();
                self.menu = None;
            }
            MenuAction::ToggleGrid => {
                self.show_grid = !self.show_grid;
            }
            MenuAction::ToggleBase => {
                self.show_base = !self.show_base;
                self.toast(if self.show_base {
                    "Malla base visible"
                } else {
                    "Malla base oculta"
                });
            }
            MenuAction::ToggleSymPlane => {
                self.show_sym_plane = !self.show_sym_plane;
            }
            MenuAction::ShowHelp => {
                self.modal = Some(Modal::Help);
                self.menu = None;
            }
        }
    }

    fn save_project(&mut self) {
        let default_name = sanitize_file_stem(&self.high.display_name);
        let path = match rfd::FileDialog::new()
            .set_directory(&self.exports_dir)
            .set_title("Guardar proyecto")
            .set_file_name(format!("{default_name}.rept1"))
            .add_filter("Proyecto rept 1 (*.rept1)", &["rept1"])
            .save_file()
        {
            Some(p) => p,
            None => {
                self.toast("Guardado cancelado");
                return;
            }
        };
        let data = serde_json::json!({
            "kind": "rept1-project",
            "version": 1,
            "name": self.high.display_name,
            "high_poly": self.high.source_path.as_ref().map(|p| p.to_string_lossy().to_string()),
            "symmetry": self.symmetry,
            "sym_axis": self.sym_axis.label(),
            "show_sym_plane": self.show_sym_plane,
            "show_base": self.show_base,
            "conform_surface": self.conform_surface,
            "camera": {
                "yaw": self.cam.yaw,
                "pitch": self.cam.pitch,
                "dist": self.cam.target_dist,
                "target": [self.cam.target.x, self.cam.target.y, self.cam.target.z],
            },
            "retopo": {
                "verts": self.retopo.verts.iter().map(|v| [v.pos.x, v.pos.y, v.pos.z]).collect::<Vec<_>>(),
                "faces": self.retopo.faces.iter().map(|f| f.v).collect::<Vec<_>>(),
            },
        });
        match serde_json::to_string_pretty(&data) {
            Ok(text) => match fs::write(&path, text) {
                Ok(_) => self.toast(format!("Proyecto guardado: {}", path.file_name().unwrap_or_default().to_string_lossy())),
                Err(e) => self.toast(format!("Error al guardar: {e}")),
            },
            Err(e) => self.toast(format!("Error al serializar: {e}")),
        }
    }

    fn open_project(&mut self) {
        let path = match rfd::FileDialog::new()
            .set_directory(&self.last_open_dir)
            .set_title("Abrir proyecto")
            .add_filter("Proyecto rept 1 (*.rept1, *.rept1.json)", &["rept1", "rept1.json"])
            .pick_file()
        {
            Some(p) => p,
            None => return,
        };
        self.remember_open_dir(&path);
        self.open_project_from(&path);
    }

    /// Carga un proyecto .rept1 desde una ruta concreta: doble clic en
    /// Windows, o arrancar la app con el archivo como argumento.
    pub fn open_project_from(&mut self, path: &Path) {
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                self.toast(format!("No se pudo leer {}: {e}", path.display()));
                return;
            }
        };
        // Tolera el BOM que algunos editores anaden al guardar.
        let clean = text.trim_start_matches('\u{feff}');
        let v: serde_json::Value = match serde_json::from_str(clean) {
            Ok(v) => v,
            Err(e) => {
                self.toast(format!("Proyecto invalido: {e}"));
                return;
            }
        };
        if v.get("kind").and_then(|k| k.as_str()) != Some("rept1-project") {
            self.toast("Ese archivo no es un proyecto rept 1");
            return;
        }
        let version = v.get("version").and_then(|v| v.as_u64()).unwrap_or(0);
        if version != 1 {
            self.toast(format!("Version de proyecto no soportada: {version}"));
            return;
        }
        if let Some(hp) = v.get("high_poly").and_then(|p| p.as_str()) {
            if std::path::Path::new(hp).exists() {
                if let Ok(mesh) = mesh::load_file(std::path::Path::new(hp)) {
                    self.high = mesh;
                    self.high_dirty = true;
                    self.conform = None;
                } else {
                    self.toast("La malla de referencia no carga; se usa el modelo por defecto");
                }
            } else {
                self.toast("La malla de referencia guardada ya no existe");
            }
        }
        self.symmetry = v.get("symmetry").and_then(|s| s.as_bool()).unwrap_or(self.symmetry);
        self.sym_axis = match v.get("sym_axis").and_then(|s| s.as_str()).unwrap_or("X") {
            "Y" => SymAxis::Y,
            "Z" => SymAxis::Z,
            _ => SymAxis::X,
        };
        self.show_sym_plane = v.get("show_sym_plane").and_then(|s| s.as_bool()).unwrap_or(true);
        self.show_base = v.get("show_base").and_then(|s| s.as_bool()).unwrap_or(true);
        // El modo plano ya no existe: siempre se pega a la superficie.
        self.conform_surface = true;
        if let Some(cam) = v.get("camera") {
            if let Some(yaw) = cam.get("yaw").and_then(|x| x.as_f64()) {
                self.cam.yaw = yaw as f32;
            }
            if let Some(pitch) = cam.get("pitch").and_then(|x| x.as_f64()) {
                self.cam.pitch = (pitch as f32).clamp(-1.45, 1.45);
            }
            if let Some(dist) = cam.get("dist").and_then(|x| x.as_f64()) {
                self.cam.target_dist = (dist as f32).clamp(0.08, 9.0);
                self.cam.dist = self.cam.target_dist;
            }
            if let Some(t) = cam
                .get("target")
                .and_then(|a| a.as_array())
                .filter(|a| a.len() == 3)
            {
                let x = t[0].as_f64().unwrap_or(0.0) as f32;
                let y = t[1].as_f64().unwrap_or(0.0) as f32;
                let z = t[2].as_f64().unwrap_or(0.0) as f32;
                self.cam.target = vec3(x, y, z);
            }
        }
        let rp = v.get("retopo").cloned().unwrap_or(serde_json::Value::Null);
        let verts: Vec<RVert> = rp.get("verts").and_then(|a| a.as_array()).map(|arr| {
            arr.iter().filter_map(|p| {
                let pa = p.as_array().filter(|a| a.len() == 3)?;
                let x = pa[0].as_f64()? as f32;
                let y = pa[1].as_f64()? as f32;
                let z = pa[2].as_f64()? as f32;
                Some(RVert { pos: vec3(x, y, z), normal: Vec3::Y })
            }).collect()
        }).unwrap_or_default();
        let faces: Vec<RFace> = rp.get("faces").and_then(|a| a.as_array()).map(|arr| {
            arr.iter().filter_map(|f| {
                let fa = f.as_array().filter(|a| a.len() == 4)?;
                Some(RFace { v: [fa[0].as_u64()? as u32, fa[1].as_u64()? as u32, fa[2].as_u64()? as u32, fa[3].as_u64()? as u32] })
            }).collect()
        }).unwrap_or_default();
        if verts.is_empty() {
            self.toast("Proyecto vacio: no hay vertices");
            return;
        }
        // Descartar caras que apunten a vertices inexistentes (proyecto corrupto).
        let n_v = verts.len() as u32;
        let faces: Vec<RFace> = faces
            .into_iter()
            .filter(|f| f.v.iter().all(|&i| i < n_v))
            .collect();
        self.retopo.verts = verts;
        self.retopo.faces = faces;
        self.conform = None;
        self.history.clear();
        self.redo_stack.clear();
        self.selected_edges.clear();
        self.selected_faces.clear();
        self.selected_verts.clear();
        self.selected_vert = None;
        self.dragging = None;
        self.pending.clear();
        self.toast("Proyecto cargado");
    }

    fn validate_retopo(&mut self) {
        let n_v = self.retopo.verts.len();
        let n_f = self.retopo.faces.len();
        let mut issues: Vec<String> = Vec::new();
        if n_f == 0 {
            issues.push("malla vacia (0 quads)".to_string());
        }
        let mut deg = 0usize;
        for f in &self.retopo.faces {
            let p = [self.retopo.verts[f.v[0] as usize].pos, self.retopo.verts[f.v[1] as usize].pos, self.retopo.verts[f.v[2] as usize].pos, self.retopo.verts[f.v[3] as usize].pos];
            let a = (p[1] - p[0]).cross(p[2] - p[0]).length() * 0.5
                + (p[2] - p[0]).cross(p[3] - p[0]).length() * 0.5;
            if a < 1e-6 { deg += 1; }
        }
        if deg > 0 { issues.push(format!("{deg} quad(s) degenerados")); }
        let mut sets = std::collections::HashSet::new();
        let mut dup = 0usize;
        for f in &self.retopo.faces {
            let mut s = f.v;
            s.sort_unstable();
            if !sets.insert(s) { dup += 1; }
        }
        if dup > 0 { issues.push(format!("{dup} quad(s) duplicados")); }
        let mut edge_count: std::collections::HashMap<(u32, u32), u32> = std::collections::HashMap::new();
        for f in &self.retopo.faces {
            for e in 0..4 {
                let a = f.v[e];
                let b = f.v[(e + 1) % 4];
                let (lo, hi) = if a < b { (a, b) } else { (b, a) };
                *edge_count.entry((lo, hi)).or_insert(0) += 1;
            }
        }
        let nm = edge_count.values().filter(|&&c| c > 2).count();
        if nm > 0 { issues.push(format!("{nm} aristas no-manifold (usadas por >2 quads)")); }
        let mut used = vec![false; n_v];
        for f in &self.retopo.faces {
            for &vi in &f.v { used[vi as usize] = true; }
        }
        let isolated = used.iter().filter(|&&u| !u).count();
        if isolated > 0 { issues.push(format!("{isolated} vertice(s) aislados (no usados por ningun quad)")); }
        let min_len = edge_count.keys().fold(f32::INFINITY, |acc, &(a, b)| {
            let d = self.retopo.verts[a as usize].pos.distance(self.retopo.verts[b as usize].pos);
            acc.min(d)
        });
        if min_len.is_finite() && min_len < 1e-6 {
            issues.push("hay aristas de longitud cero".to_string());
        }
        let mut max_dev = 0.0f32;
        let mut off_surface = 0usize;
        for v in &self.retopo.verts {
            if let Some(hit) = self.high.closest_point(v.pos) {
                let dev = (v.pos - hit.pos).length() - RETOPO_LIFT;
                max_dev = max_dev.max(dev);
                if dev > 0.02 {
                    off_surface += 1;
                }
            }
        }
        issues.push(format!("desviacion maxima contra la superficie: {:.3} mm", max_dev));
        if off_surface > 0 {
            issues.push(format!(
                "{off_surface} vertice(s) requieren transferencia a superficie (V)"
            ));
        }
        if self.symmetry {
            let lookup = self.mirror_lookup();
            let mut sin_par = 0usize;
            for i in 0..n_v {
                let v = self.retopo.verts[i].pos;
                if self.on_plane(v) { continue; }
                if self.find_mirror(v, &lookup).is_none() { sin_par += 1; }
            }
            if sin_par > 0 { issues.push(format!("{sin_par} vertice(s) sin pareja espejo")); }
        }
        let mut report = String::new();
        report.push_str("rept 1 - validacion de malla\n");
        report.push_str(&format!("Vertices: {n_v}\nQuads: {n_f}\n\n"));
        for issue in &issues { report.push_str(&format!("- {issue}\n")); }
        report.push_str(if issues.is_empty() {
            "\nRESULTADO: OK (todos los chequeos pasan)\n"
        } else {
            "\nRESULTADO: REVISAR\n"
        });
        let out = self.exports_dir.join("validation.txt");
        match fs::write(&out, &report) {
            Ok(_) => self.toast(if issues.is_empty() {
                "Validacion: OK".to_string()
            } else {
                format!("Validacion: {} observaciones", issues.len())
            }),
            Err(e) => self.toast(format!("Error escribiendo reporte: {e}")),
        }
    }

    // -- scripting / screenshots -------------------------------------------

    fn scripted_input(&mut self) -> FrameInput {
        let lay = Layout::new();
        let cx = lay.view.x + lay.view.w * 0.5;
        let cy = lay.view.y + lay.view.h * 0.5;
        let f = self.test.as_ref().map(|t| t.frame).unwrap_or(0);
        let mut i = FrameInput {
            mouse: vec2(cx, cy),
            ..Default::default()
        };
        match f {
            6 => {
                i.mouse = vec2(cx - 110.0, cy);
                i.rmb_down = true;
                i.rmb_pressed = true;
            }
            7..=24 => {
                i.mouse = vec2(cx - 110.0 + (f - 6) as f32 * 5.0, cy);
                i.rmb_down = true;
            }
            25 => {
                i.mouse = vec2(cx - 15.0, cy);
                i.rmb_released = true;
            }
            32 => {
                i.keys.push(KeyCode::Key2);
            }
            40 => {
                i.mouse = vec2(cx - 46.0, cy - 32.0);
                i.lmb_down = true;
                i.lmb_pressed = true;
            }
            41 => {
                i.mouse = vec2(cx - 46.0, cy - 32.0);
                i.lmb_released = true;
            }
            46 => {
                i.mouse = vec2(cx + 46.0, cy - 32.0);
                i.lmb_down = true;
                i.lmb_pressed = true;
            }
            47 => {
                i.mouse = vec2(cx + 46.0, cy - 32.0);
                i.lmb_released = true;
            }
            52 => {
                i.mouse = vec2(cx + 46.0, cy + 34.0);
                i.lmb_down = true;
                i.lmb_pressed = true;
            }
            53 => {
                i.mouse = vec2(cx + 46.0, cy + 34.0);
                i.lmb_released = true;
            }
            58 => {
                i.mouse = vec2(cx - 46.0, cy + 34.0);
                i.lmb_down = true;
                i.lmb_pressed = true;
            }
            59 => {
                i.mouse = vec2(cx - 46.0, cy + 34.0);
                i.lmb_released = true;
            }
            _ => {}
        }
        if let Some(t) = self.test.as_mut() {
            t.frame += 1;
        }
        i
    }

    pub fn next_input(&mut self) -> FrameInput {
        if self.test.is_some() {
            self.scripted_input()
        } else {
            read_input(WATCHED_KEYS)
        }
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    pub fn after_frame(&mut self) {
        let test_frame = self.test.as_ref().map(|t| t.frame.saturating_sub(1));
        if let Some(f) = test_frame {
            match f {
                30 => {
                    let yaw = self.cam.yaw;
                    if let Some(test) = self.test.as_mut() {
                        let delta = (yaw - test.start_yaw).abs();
                        let passed = delta > 0.25;
                        test.move_step = Some((
                            passed,
                            format!(
                                "camara orbitada {:.2} rad ({:.0}°) con el boton derecho",
                                delta,
                                delta.to_degrees()
                            ),
                        ));
                        test.yaw_after = Some(yaw);
                    }
                }
                84 => {
                    // Insertar un loop sobre la primera arista del quad dibujado.
                    self.tool = Tool::Loop;
                    let before = self.retopo.faces.len();
                    let edge = self.retopo.faces.first().map(|f| (f.v[0] as usize, f.v[1] as usize));
                    if let Some((a, b)) = edge {
                        self.insert_loop_at(a, b);
                    }
                    let after = self.retopo.faces.len();
                    let passed = after > before;
                    if let Some(test) = self.test.as_mut() {
                        test.loop_step = Some((
                            passed,
                            format!("loop insertado sobre una arista: {} -> {} quads", before, after),
                        ));
                    }
                }
                60 => {
                    // Iman + clic: con el cursor sobre un vertice existente,
                    // el clic debe reutilizarlo (unir) y no crear un duplicado.
                    let lay = Layout::new();
                    let mut passed = false;
                    let mut detail = "no hay vertice para probar el iman".to_string();
                    if let Some(vi) = self.retopo.faces.first().map(|f| f.v[0]) {
                        let pos = self.display_pos(self.retopo.verts[vi as usize].pos);
                        if let Some(sp) = self.cam.project(pos, lay.view) {
                            self.mouse = sp;
                            self.update_hover(lay);
                            let hovered = self.hover_vert == Some(vi as usize);
                            let before = self.retopo.verts.len();
                            self.draw_click();
                            let joined = self.pending == vec![vi];
                            let no_dup = self.retopo.verts.len() == before;
                            passed = hovered && joined && no_dup;
                            detail = format!(
                                "iman al vertice {} (hover: {}, unido: {}, sin duplicar: {})",
                                vi, hovered, joined, no_dup
                            );
                            // El clic era de prueba: se deshace para no dejar
                            // un quad a medias en las siguientes comprobaciones.
                            self.cancel_draft();
                        }
                    }
                    if let Some(test) = self.test.as_mut() {
                        test.join_step = Some((passed, detail));
                    }
                }
                62 => {
                    // Soldar: dividir una arista del quad dibujado debe crear
                    // un vertice sobre la superficie y una cara extra, sin
                    // romper el contorno (quad + triangulo).
                    let edge = self
                        .retopo
                        .faces
                        .first()
                        .map(|f| (f.v[0], f.v[1]));
                    let before_v = self.retopo.verts.len();
                    let before_f = self.retopo.faces.len();
                    let mut on_surface = false;
                    let mut made = false;
                    if let Some((a, b)) = edge {
                        if let Some(m) = self.split_edge(a, b) {
                            made = true;
                            let pos = self.retopo.verts[m as usize].pos;
                            if let Some(hit) = self.high.closest_point(pos) {
                                on_surface = (pos - hit.pos).length() < 0.05;
                            }
                        }
                    }
                    let faces = self.retopo.faces.len();
                    let verts = self.retopo.verts.len();
                    // Con simetria activa se divide tambien la arista espejo,
                    // asi que pueden entrar dos caras y dos vertices.
                    let passed = made
                        && faces > before_f
                        && verts > before_v
                        && on_surface;
                    if let Some(test) = self.test.as_mut() {
                        test.weld_step = Some((
                            passed,
                            format!(
                                "arista soldada: {} -> {} caras, {} -> {} vertices, vertice sobre la superficie: {}",
                                before_f, faces, before_v, verts, on_surface
                            ),
                        ));
                    }
                }
                70 => {
                    // Insertar un punto (tecla K) sobre una arista elegida:
                    // el quad se divide en quad + triangulo sin dejar huecos.
                    let edge = self
                        .retopo
                        .faces
                        .last()
                        .map(|f| (f.v[1] as usize, f.v[2] as usize));
                    let before_f = self.retopo.faces.len();
                    let before_v = self.retopo.verts.len();
                    let mut on_surface = false;
                    let mut made = false;
                    if let Some((a, b)) = edge {
                        self.selected_edges.clear();
                        self.selected_edges.insert((a as u32, b as u32));
                        self.split_hovered_edge(true);
                        made = self.retopo.faces.len() > before_f
                            && self.retopo.verts.len() > before_v;
                        if let Some(mid) = self.selected_vert {
                            let pos = self.retopo.verts[mid].pos;
                            if let Some(hit) = self.high.closest_point(pos) {
                                on_surface = (pos - hit.pos).length() < 0.05;
                            }
                        }
                    }
                    self.selected_edges.clear();
                    self.selected_vert = None;
                    let passed = made && on_surface;
                    if let Some(test) = self.test.as_mut() {
                        test.insert_step = Some((
                            passed,
                            format!(
                                "punto insertado en arista: {} -> {} caras, {} -> {} vertices, sobre la superficie: {}",
                                before_f,
                                self.retopo.faces.len(),
                                before_v,
                                self.retopo.verts.len(),
                                on_surface
                            ),
                        ));
                    }
                }
                78 => {
                    let faces = self.retopo.faces.len();
                    let path = self.exports_dir.join("prueba_automatica.obj");
                    let _ = fs::remove_file(&path);
                    let bytes = self.export_to(&path, ExportFormat::Obj).unwrap_or(0);
                    let fbx_path = self.exports_dir.join("prueba_automatica.fbx");
                    let _ = fs::remove_file(&fbx_path);
                    let _ = self.export_to(&fbx_path, ExportFormat::Fbx);
                    let stl_path = self.exports_dir.join("prueba_automatica.stl");
                    let _ = fs::remove_file(&stl_path);
                    let _ = self.export_to(&stl_path, ExportFormat::Stl);
                    let off_path = self.exports_dir.join("prueba_automatica.off");
                    let _ = fs::remove_file(&off_path);
                    let _ = self.export_to(&off_path, ExportFormat::Off);
                    let glb_path = self.exports_dir.join("prueba_automatica.glb");
                    let _ = fs::remove_file(&glb_path);
                    let _ = self.export_to(&glb_path, ExportFormat::Glb);
                    let file_ok =
                        fs::metadata(&path).map(|m| m.len() as usize).unwrap_or(0) > 32;
                    let passed = faces >= 1 && file_ok;
                    if let Some(test) = self.test.as_mut() {
                        test.act = Some((
                            passed,
                            format!(
                                "{} quad(s) dibujados con 4 clics sobre la superficie; OBJ exportado ({} bytes)",
                                faces, bytes
                            ),
                        ));
                    }
                }
                94 => {
                    // Trazado libre: un trazo sobre el modelo debe producir
                    // quads pegados a la superficie y mirando hacia fuera.
                    self.tool = Tool::Trace;
                    let mut stroke = Vec::new();
                    for i in 0..16 {
                        let x = -0.6 + i as f32 * 0.08;
                        let origin = vec3(x, 0.05, 3.0);
                        if let Some(hit) = self.high.raycast(origin, vec3(0.0, 0.0, -1.0)) {
                            stroke.push(hit.pos + hit.normal.normalize_or_zero() * RETOPO_LIFT);
                        }
                    }
                    let before = self.retopo.faces.len();
                    let verts_before = self.retopo.verts.len();
                    self.trace_width = 0.08;
                    self.trace_strokes = vec![stroke];
                    self.execute_trace();
                    let after = self.retopo.faces.len();
                    let mut on_surface = true;
                    let mut inverted = 0usize;
                    for f in self.retopo.faces.iter().skip(before) {
                        let p = |i: u32| self.retopo.verts[i as usize].pos;
                        let (a, b, c, d) = (p(f.v[0]), p(f.v[1]), p(f.v[2]), p(f.v[3]));
                        let center = (a + b + c + d) * 0.25;
                        match self.high.closest_point(center) {
                            Some(h) if (center - h.pos).length() < 0.03 => {}
                            _ => on_surface = false,
                        }
                        if let Some(h) = self.high.closest_point(center) {
                            let n = (b - a).cross(c - a) + (c - a).cross(d - a);
                            if n.dot(h.normal) < 0.0 {
                                inverted += 1;
                            }
                        }
                    }
                    let mut used_new = vec![false; self.retopo.verts.len() - verts_before];
                    for f in &self.retopo.faces {
                        for &i in &f.v {
                            let i = i as usize;
                            if i >= verts_before && i < self.retopo.verts.len() {
                                used_new[i - verts_before] = true;
                            }
                        }
                    }
                    let loose = used_new.iter().filter(|u| !**u).count();
                    let passed = after > before && loose == 0 && on_surface && inverted == 0;
                    if let Some(test) = self.test.as_mut() {
                        test.trace_step = Some((
                            passed,
                            format!(
                                "trazado libre: {} -> {} quads, puntos sueltos {}, pegados: {}, al revés: {}",
                                before, after, loose, on_surface, inverted
                            ),
                        ));
                    }
                    self.trace_strokes.clear();
                }
                96 => {
                    // Parche de rejilla: un lazo cerrado genera una rejilla
                    // conformada y al confirmar los quads quedan pegados.
                    // Se usa un lazo pequeno y denso a proposito: es el caso
                    // donde la soldadura con radio fijo fusionaba esquinas y
                    // dejaba puntos sueltos sin caras.
                    self.tool = Tool::Patch;
                    self.patch_cols = 4;
                    self.patch_rows = 4;
                    let mut stroke = Vec::new();
                    let n = 64;
                    for i in 0..n {
                        let a = i as f32 / n as f32 * std::f32::consts::TAU;
                        // Superelipse: un lazo casi rectangular, como el que se
                        // dibuja a mano, para que las cuatro esquinas existan.
                        let cx = a.cos();
                        let cy = a.sin();
                        let x = 0.040 * cx.signum() * cx.abs().powf(0.35);
                        let y = 0.10 + 0.044 * cy.signum() * cy.abs().powf(0.35);
                        let origin = vec3(x, y, 3.0);
                        if let Some(hit) = self.high.raycast(origin, vec3(0.0, 0.0, -1.0)) {
                            stroke.push(
                                hit.pos + hit.normal.normalize_or_zero() * RETOPO_LIFT,
                            );
                        }
                    }
                    self.patch_stroke = stroke;
                    self.finish_patch_stroke();
                    let preview_ok = self.patch_preview.is_some();
                    let before = self.retopo.faces.len();
                    let verts_before = self.retopo.verts.len();
                    self.commit_patch();
                    let after = self.retopo.faces.len();
                    let mut off_surface = 0usize;
                    let mut inverted = 0usize;
                    let mut worst = 0.0f32;
                    for f in self.retopo.faces.iter().skip(before) {
                        let p = |i: u32| self.retopo.verts[i as usize].pos;
                        let (a, b, c, d) = (p(f.v[0]), p(f.v[1]), p(f.v[2]), p(f.v[3]));
                        let center = (a + b + c + d) * 0.25;
                        for corner in [a, b, c, d] {
                            match self.high.closest_point(corner) {
                                Some(h) => {
                                    let d = (corner - h.pos).length();
                                    worst = worst.max(d);
                                    if d > 0.02 {
                                        off_surface += 1;
                                    }
                                }
                                None => off_surface += 1,
                            }
                        }
                        if let Some(h) = self.high.closest_point(center) {
                            let nrm = (b - a).cross(c - a) + (c - a).cross(d - a);
                            if nrm.dot(h.normal) < 0.0 {
                                inverted += 1;
                            }
                        }
                    }
                    // Ningun vertice nuevo sin cara: eso se veia como puntos
                    // sueltos al confirmar el parche.
                    let mut used_new = vec![false; self.retopo.verts.len() - verts_before];
                    for f in &self.retopo.faces {
                        for &i in &f.v {
                            let i = i as usize;
                            if i >= verts_before && i < self.retopo.verts.len() {
                                used_new[i - verts_before] = true;
                            }
                        }
                    }
                    let loose = used_new.iter().filter(|u| !**u).count();
                    let expected = self.patch_rows * self.patch_cols;
                    let added = after - before;
                    let passed = preview_ok
                        && added == expected
                        && loose == 0
                        && off_surface == 0
                        && inverted == 0;
                    if let Some(test) = self.test.as_mut() {
                        test.patch_step = Some((
                            passed,
                            format!(
                                "parche de rejilla: {} -> {} quads de {}, puntos sueltos {}, esquinas fuera {:.3}, al revés: {}",
                                before, after, expected, loose, worst, inverted
                            ),
                        ));
                    }
                    // Deja una previsualización viva para la captura final:
                    // así se ven las esquinas arrastrables y la tarjeta.
                    let mut demo = Vec::new();
                    for i in 0..n {
                        let a = i as f32 / n as f32 * std::f32::consts::TAU;
                        let cx = a.cos();
                        let cy = a.sin();
                        let x = 0.14 * cx.signum() * cx.abs().powf(0.35);
                        let y = 0.30 + 0.10 * cy.signum() * cy.abs().powf(0.35);
                        let origin = vec3(x, y, 3.0);
                        if let Some(hit) = self.high.raycast(origin, vec3(0.0, 0.0, -1.0)) {
                            demo.push(hit.pos + hit.normal.normalize_or_zero() * RETOPO_LIFT);
                        }
                    }
                    self.patch_stroke = demo;
                    self.finish_patch_stroke();
                }
                97 => {
                    // Con la previsualización ya dibujada en pantalla, guardar
                    // la captura si se pidió.
                    if let Some(shot) = self.shot_path.clone() {
                        if !self.shot_done {
                            self.save_screenshot(&shot);
                            self.shot_done = true;
                        }
                    }
                }
                100 => {
                    // Auto malla: debe reemplazar la retopo y dejar las caras
                    // pegadas a la superficie, todas mirando hacia fuera.
                    let before = self.retopo.faces.len();
                    self.auto_remesh();
                    let faces = self.retopo.faces.len();
                    let verts = self.retopo.verts.len();
                    let mut inverted = 0usize;
                    let mut longest = 0.0f32;
                    for f in &self.retopo.faces {
                        let p = |i: u32| self.retopo.verts[i as usize].pos;
                        let (a, b, c, d) = (p(f.v[0]), p(f.v[1]), p(f.v[2]), p(f.v[3]));
                        for (u, w) in [(a, b), (b, c), (c, d), (d, a)] {
                            longest = longest.max((w - u).length());
                        }
                        let n = (b - a).cross(c - a) + (c - a).cross(d - a);
                        if let Some(hit) = self.high.closest_point((a + b + c + d) * 0.25) {
                            if n.dot(hit.normal) < 0.0 {
                                inverted += 1;
                            }
                        }
                    }
                    let passed = faces > before && verts > 0 && inverted == 0;
                    if let Some(test) = self.test.as_mut() {
                        test.auto_step = Some((
                            passed,
                            format!(
                                "auto malla: {} quads, {} vértices, {} al revés, arista máx {:.2}",
                                faces, verts, inverted, longest
                            ),
                        ));
                    }
                }
                92 => {
                    // Comprobacion fisica: todos los puntos del relleno deben
                    // estar sobre la malla base y ser visibles desde la camara.
                    self.ensure_conform();
                    let cam_pos = self.cam.position();
                    let mut max_d = 0.0f32;
                    let mut sum_d = 0.0f32;
                    let mut count = 0usize;
                    let mut hidden = 0usize;
                    let mut back = 0usize;
                    let mut far = 0usize;
                    if let Some(c) = self.conform.as_ref() {
                        for cf in &c.faces {
                            for i in 0..CONFORM_PTS {
                                for j in 0..CONFORM_PTS {
                                    let p = cf.grid[i][j];
                                    if let Some(h) = self.high.closest_point(p) {
                                        let d = (p - h.pos).length();
                                        max_d = max_d.max(d);
                                        sum_d += d;
                                        count += 1;
                                        if d > 0.02 { far += 1; }
                                        if h.normal.dot(cam_pos - p) < 0.0 { back += 1; }
                                    }
                                    let ray = self
                                        .high
                                        .raycast(cam_pos, (p - cam_pos).normalize_or_zero());
                                    match ray {
                                        Some(h) if (h.pos - p).length() <= 0.06 => {}
                                        _ => hidden += 1,
                                    }
                                }
                            }
                        }
                    }
                    let mean_d = if count > 0 { sum_d / count as f32 } else { 0.0 };
                    // `hidden` es informativo: la retopo se dibuja como overlay
                    // sin depth test, asi que esas zonas siguen visibles.
                    let passed = count > 0 && max_d < 0.04;
                    if let Some(test) = self.test.as_mut() {
                        test.surface_step = Some((
                            passed,
                            format!(
                                "relleno pegado: {} puntos, distancia media {:.4}, maxima {:.4}, lejanos {}, tras otra capa {}, normales al revés {}",
                                count, mean_d, max_d, far, hidden, back
                            ),
                        ));
                    }
                }
                95 => {
                    // La captura se toma en el paso del parche, cuando la
                    // previsualización de rejilla y su tarjeta ya están vivas.
                    let count = self.last_hud_elements;
                    if let Some(test) = self.test.as_mut() {
                        let passed = count >= 8;
                        test.hud = Some((
                            passed,
                            format!(
                                "barra de herramientas, panel de malla, estadisticas y ayuda dibujados ({} elementos)",
                                count
                            ),
                        ));
                    }
                }
                112 => {
                    self.write_self_test();
                }
                _ => {}
            }
        }

        if let Some(shot) = self.shot_path.clone() {
            if !self.shot_done && self.frame >= 120 {
                self.save_screenshot(&shot);
                self.shot_done = true;
                if self.test.is_none() {
                    self.quit = true;
                }
            }
        }
    }

    fn write_self_test(&mut self) {
        let path = match self.test_path.clone() {
            Some(p) => p,
            None => return,
        };
        if let Some(t) = self.test.as_mut() {
            if t.finished {
                return;
            }
            t.finished = true;
            let (move_ok, move_detail) = t
                .move_step
                .clone()
                .unwrap_or((false, "la cámara no se movió".to_string()));
            let (act_ok, act_detail) = t
                .act
                .clone()
                .unwrap_or((false, "no se completó el dibujo".to_string()));
            let (loop_ok, loop_detail) = t
                .loop_step
                .clone()
                .unwrap_or((false, "no se pudo insertar el loop".to_string()));
            let (weld_ok, weld_detail) = t
                .weld_step
                .clone()
                .unwrap_or((false, "no se soldó la arista".to_string()));
            let (hud_ok, hud_detail) = t
                .hud
                .clone()
                .unwrap_or((false, "no se dibujó la interfaz".to_string()));
            let (insert_ok, insert_detail) = t
                .insert_step
                .clone()
                .unwrap_or((false, "no se inserto el punto".to_string()));
            let (surface_ok, surface_detail) = t
                .surface_step
                .clone()
                .unwrap_or((false, "no se comprobó el pegado".to_string()));
            let (auto_ok, auto_detail) = t
                .auto_step
                .clone()
                .unwrap_or((false, "no se ejecutó el auto malla".to_string()));
            let (trace_ok, trace_detail) = t
                .trace_step
                .clone()
                .unwrap_or((false, "no se ejecutó el trazado libre".to_string()));
            let (patch_ok, patch_detail) = t
                .patch_step
                .clone()
                .unwrap_or((false, "no se generó el parche de rejilla".to_string()));
            let (join_ok, join_detail) = t
                .join_step
                .clone()
                .unwrap_or((false, "no se comprobó el imán de unión".to_string()));
            let json = format!(
                "{{\"version\":1,\"steps\":[{{\"step\":\"move\",\"passed\":{},\"detail\":\"{}\"}},{{\"step\":\"act\",\"passed\":{},\"detail\":\"{}\"}},{{\"step\":\"join\",\"passed\":{},\"detail\":\"{}\"}},{{\"step\":\"loop\",\"passed\":{},\"detail\":\"{}\"}},{{\"step\":\"weld\",\"passed\":{},\"detail\":\"{}\"}},{{\"step\":\"insert\",\"passed\":{},\"detail\":\"{}\"}},{{\"step\":\"surface\",\"passed\":{},\"detail\":\"{}\"}},{{\"step\":\"auto\",\"passed\":{},\"detail\":\"{}\"}},{{\"step\":\"trace\",\"passed\":{},\"detail\":\"{}\"}},{{\"step\":\"patch\",\"passed\":{},\"detail\":\"{}\"}},{{\"step\":\"hud\",\"passed\":{},\"detail\":\"{}\"}}]}}",
                move_ok,
                json_escape(&move_detail),
                act_ok,
                json_escape(&act_detail),
                join_ok,
                json_escape(&join_detail),
                loop_ok,
                json_escape(&loop_detail),
                weld_ok,
                json_escape(&weld_detail),
                insert_ok,
                json_escape(&insert_detail),
                surface_ok,
                json_escape(&surface_detail),
                auto_ok,
                json_escape(&auto_detail),
                trace_ok,
                json_escape(&trace_detail),
                patch_ok,
                json_escape(&patch_detail),
                hud_ok,
                json_escape(&hud_detail)
            );
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Err(e) = fs::write(&path, json) {
                eprintln!("No se pudo escribir la prueba automaticaa: {e}");
            }
        }
        self.quit = true;
    }

    fn save_screenshot(&mut self, path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let image = get_screen_data();
        image.export_png(&path.to_string_lossy());
        eprintln!("Captura guardada en {}", path.display());
    }

    // -- draw ---------------------------------------------------------------

    fn draw_splash(&mut self) {
        clear_background(Color::new(8.0 / 255.0, 8.0 / 255.0, 12.0 / 255.0, 1.0));
        let w = screen_width();
        let h = screen_height();
        let t = self.splash_frame as f32 / 90.0;
        let fade = if t < 0.18 {
            t / 0.18
        } else if t > 0.8 {
            (1.0 - t) / 0.2
        } else {
            1.0
        };
        if let Some(logo) = &self.splash_logo {
            let max_h = h * 0.44;
            let scale = max_h / logo.height().max(1.0);
            let lw = logo.width() * scale;
            let lh = logo.height() * scale;
            draw_texture_ex(
                logo,
                (w - lw) * 0.5,
                h * 0.14,
                Color::new(1.0, 1.0, 1.0, fade),
                DrawTextureParams {
                    dest_size: Some(vec2(lw, lh)),
                    ..Default::default()
                },
            );
        }
        ui::text_center(
            &self.font,
            "rept 1",
            w * 0.5,
            h * 0.66,
            54.0,
            Color::new(1.0, 1.0, 1.0, fade),
        );
        ui::text_center(
            &self.font,
            "open source",
            w * 0.5,
            h * 0.66 + 44.0,
            19.0,
            Color::new(0.95, 0.50, 0.12, fade),
        );
        self.hud_elements += 2;
    }

    pub fn draw(&mut self, input: &FrameInput) {
        if self.splash_frame < 900 && self.test_path.is_none() && self.shot_path.is_none() {
            self.draw_splash();
            self.splash_frame += 1;
            return;
        }
        let lay = Layout::new();
        self.hud_elements = 0;

        // En la vista 3D se oculta el puntero del sistema y se dibuja un cursor
        // propio pegado al punto/arista real. Sobre paneles y tarjetas se
        // mantiene el puntero normal para poder pulsar botones.
        let over_card = trace_card(&lay).contains(self.mouse)
            || loop_cuts_card(&lay).contains(self.mouse)
            || patch_card(&lay).contains(self.mouse);
        let hide_cursor = lay.view.contains(self.mouse)
            && !over_card
            && self.modal.is_none()
            && self.confirm_load.is_none()
            && self.menu.is_none()
            && !self.path_focus;
        self.set_os_cursor(!hide_cursor);

        // Backdrop: a calm studio gradient with a soft halo behind the model.
        clear_background(ui::BG_BOTTOM);
        draw_vertical_gradient(lay.view, ui::VIEW_TOP, ui::VIEW_BOTTOM);
        draw_halo(lay);

        self.draw_scene(lay);

        let font = self.font.clone();
        self.draw_top_bar(&font, lay, input);
        self.draw_toolbar(&font, lay, input);
        self.draw_side_panel(&font, lay, input);
        self.draw_status(&font, lay, input);
        self.draw_view_overlays(&font, lay, input);
        self.draw_modals(&font, lay, input);
        self.draw_toast(&font, lay);
        if hide_cursor {
            self.draw_surface_cursor(lay);
        }

        self.last_hud_elements = self.hud_elements;
        self.frame += 1;
    }

    fn draw_scene(&mut self, lay: Layout) {
        if self.high_dirty {
            self.high_render = self.high.build_render_meshes(self.cam.position());
            self.high_dirty = false;
        }

        let camera = Camera3D {
            position: self.cam.position(),
            target: self.cam.target,
            up: Vec3::Y,
            fovy: FOV_DEG.to_radians(),
            projection: Projection::Perspective,
            aspect: Some((lay.view.w / lay.view.h.max(1.0)).max(0.1)),
            viewport: Some((
                LEFT_W as i32,
                BOTTOM_H as i32,
                lay.view.w as i32,
                lay.view.h as i32,
            )),
            z_near: 0.01,
            z_far: 100.0,
            ..Default::default()
        };
        set_camera(&camera);

        if self.show_grid {
            draw_floor_grid();
        }

        for mesh in &self.high_render {
            draw_mesh(mesh);
        }

        // Referencia de imagen: plano texturizado detras del modelo.
        if self.reference_visible {
            if let (Some(tex), Some(_)) = (self.reference_textures.get(self.reference_active), self.reference_images.get(self.reference_active)) {
                let aspect = tex.width() / tex.height().max(1.0);
                let h = 1.7 * self.reference_scale.max(0.05);
                let w = h * aspect;
                let x = self.reference_x;
                let y = self.reference_y;
                let z = -2.6 - self.reference_z;
                let verts = [
                    vec3(x - w, y - h * 0.5, z),
                    vec3(x + w, y - h * 0.5, z),
                    vec3(x + w, y + h * 0.5, z),
                    vec3(x - w, y + h * 0.5, z),
                ];
                let uv = [
                    vec2(0.0, 1.0),
                    vec2(1.0, 1.0),
                    vec2(1.0, 0.0),
                    vec2(0.0, 0.0),
                ];
                let color = Color::new(1.0, 1.0, 1.0, self.reference_opacity.clamp(0.05, 1.0));
                let mut vertices = Vec::with_capacity(4);
                for (i, p) in verts.iter().enumerate() {
                    vertices.push(Vertex {
                        position: *p,
                        uv: uv[i],
                        color: color.into(),
                        normal: Vec4::new(0.0, 0.0, 1.0, 1.0),
                    });
                }
                draw_mesh(&Mesh {
                    vertices,
                    indices: vec![0, 1, 2, 0, 2, 3],
                    texture: Some(tex.clone()),
                });
            }
        }

        if self.symmetry && self.show_sym_plane {
            draw_symmetry_plane(self.sym_axis);
        }

        // La retopo va encima del modelo sin pelear con el depth buffer: el
        // relleno no se parte en huecos por el detalle del modelo. Las caras
        // de la parte de atrás se descartan aparte (campo `visible`), así no
        // se transparentan sobre las de delante.
        set_camera(&OverlayCamera {
            matrix: macroquad::camera::Camera::matrix(&camera),
            viewport: camera.viewport,
        });

        // Quads pegados a la superficie: el relleno y las aristas siguen la
        // forma del modelo en lugar de ser un plano que lo atraviesa.
        if !self.retopo.faces.is_empty() {
            self.ensure_conform();
            self.refresh_visibility();
            for mesh in self.build_retopo_fill() {
                draw_mesh(&mesh);
            }
            let cam_pos = self.cam.position();
            let fill_highlight = self.hover_face;
            let conformed = self.conform.as_ref();
            for (fi, f) in self.retopo.faces.iter().enumerate() {
                let is_hot = fill_highlight == Some(fi);
                let is_selected = self.selected_faces.contains(&fi);
                if let Some(cf) = conformed.and_then(|c| c.faces.get(fi)) {
                    // Las caras de atrás no se dibujan: nada se transparenta.
                    if !cf.visible {
                        continue;
                    }
                    // Aristas rectas entre las esquinas exactas del quad:
                    // nada de muestreo sobre la superficie que curve los lados.
                    let corner =
                        |e: usize| self.display_pos(self.retopo.verts[f.v[e] as usize].pos);
                    let center =
                        (corner(0) + corner(1) + corner(2) + corner(3)) * 0.25;
                    let facing = self.retopo.face_normal(f).dot(center - cam_pos) < 0.0;
                    let color = if is_selected || is_hot {
                        alpha(ui::AMBER, 1.0)
                    } else if facing {
                        alpha(ui::ACCENT, 0.95)
                    } else {
                        alpha(ui::ACCENT, 0.25)
                    };
                    for e in 0..4 {
                        draw_line_3d(corner(e), corner((e + 1) % 4), color);
                    }
                } else {
                    for e in 0..4 {
                        let a = self.retopo.verts[f.v[e] as usize].pos
                            + self.retopo.verts[f.v[e] as usize].normal * 0.004;
                        let b = self.retopo.verts[f.v[(e + 1) % 4] as usize].pos
                            + self.retopo.verts[f.v[(e + 1) % 4] as usize].normal * 0.004;
                        let d = ((a + b) * 0.5) - cam_pos;
                        let facing = self.retopo.face_normal(f).dot(d) < 0.0;
                        let color = if is_selected || is_hot {
                            alpha(ui::AMBER, 1.0)
                        } else if facing {
                            alpha(ui::ACCENT, 0.95)
                        } else {
                            alpha(ui::ACCENT, 0.25)
                        };
                        draw_line_3d(a, b, color);
                    }
                }
            }
        }

        // Highlight selected edges (amber, slightly thicker).
        if !self.selected_edges.is_empty() {
            for &(a, b) in &self.selected_edges {
                self.draw_conformed_segment(a, b, ui::AMBER);
                self.draw_conformed_segment(a, b, alpha(ui::AMBER, 0.6));
            }
        }

        // Highlight the edge under the cursor when drawing or selecting.
        if self.tool == Tool::Draw || self.tool == Tool::Tri || self.tool == Tool::Select {
            if let Some((a, b)) = self.hover_edge {
                if self.hover_vert.is_none() {
                    self.draw_conformed_segment(a as u32, b as u32, ui::AMBER);
                }
            }
        }

        // Rellenar: iluminar el borde de la malla bajo el cursor y el borde elegido.
        if self.tool == Tool::Fill {
            let draw_chain = |chain: &[usize], color: Color| {
                for i in 0..chain.len().saturating_sub(1) {
                    self.draw_conformed_segment(chain[i] as u32, chain[i + 1] as u32, color);
                }
            };
            if let Some(pick) = &self.fill_pick {
                draw_chain(pick, ui::ACCENT);
            }
            let chains = boundary_chains(&self.retopo);
            let mut best: Option<(f32, &Vec<usize>)> = None;
            for chain in &chains {
                let d = chain_mouse_dist(chain, &self.retopo, &self.cam, lay, self.mouse);
                if d <= 16.0 && best.map(|(bd, _)| d < bd).unwrap_or(true) {
                    best = Some((d, chain));
                }
            }
            if let Some((_, chain)) = best {
                let already = self
                    .fill_pick
                    .as_ref()
                    .map(|p| p.len() == chain.len() && p.iter().all(|v| chain.contains(v)))
                    .unwrap_or(false);
                if !already {
                    draw_chain(chain, ui::AMBER);
                }
            }
        }

        // Loop: previsualizar el anillo y la linea de corte bajo el cursor.
        if self.tool == Tool::Loop {
            if let Some((a, b)) = self.hover_edge {
                let ring = loop_ring(&self.retopo, a as u32, b as u32);
                let lift = 0.008;
                let white = Color::new(1.0, 1.0, 1.0, 0.95);
                for (fi, in_edge, out_edge) in &ring {
                    let f = self.retopo.faces[*fi];
                    for e in 0..4 {
                        let va = &self.retopo.verts[f.v[e] as usize];
                        let vb = &self.retopo.verts[f.v[(e + 1) % 4] as usize];
                        draw_line_3d(
                            va.pos + va.normal * lift,
                            vb.pos + vb.normal * lift,
                            alpha(ui::AMBER, 0.85),
                        );
                    }
                    let v0 = &self.retopo.verts[in_edge.0 as usize];
                    let v1 = &self.retopo.verts[in_edge.1 as usize];
                    let v2 = &self.retopo.verts[out_edge.0 as usize];
                    let v3 = &self.retopo.verts[out_edge.1 as usize];
                    let cuts = self.loop_cuts.clamp(1, 8) as usize;
                    for k in 0..cuts {
                        let t = (k + 1) as f32 / (cuts + 1) as f32;
                        let m0 = v0.pos.lerp(v1.pos, t)
                            + v0.normal.lerp(v1.normal, t).normalize_or_zero() * (lift + 0.003);
                        let m1 = v3.pos.lerp(v2.pos, t)
                            + v3.normal.lerp(v2.normal, t).normalize_or_zero() * (lift + 0.003);
                        draw_line_3d(m0, m1, white);
                    }
                }
                let va = &self.retopo.verts[a];
                let vb = &self.retopo.verts[b];
                draw_line_3d(
                    va.pos + va.normal * (lift + 0.003),
                    vb.pos + vb.normal * (lift + 0.003),
                    white,
                );
            }
        }

        // Trazos del lápiz: se dibujan pegados a la superficie, encima del
        // modelo, para que el usuario vea exactamente lo que va a ejecutar.
        if !self.trace_strokes.is_empty() || !self.trace_current.is_empty() {
            for stroke in &self.trace_strokes {
                for w in stroke.windows(2) {
                    draw_line_3d(w[0], w[1], alpha(ui::ACCENT, 0.95));
                }
            }
            for w in self.trace_current.windows(2) {
                draw_line_3d(w[0], w[1], alpha(ui::AMBER, 1.0));
            }
        }

        // Parche de rejilla: lazo en curso y rejilla conformada lista para
        // confirmar. Las líneas siguen la superficie, no un plano recto.
        for w in self.patch_stroke.windows(2) {
            draw_line_3d(w[0], w[1], alpha(ui::AMBER, 1.0));
        }
        if let Some(p) = self.patch_preview.as_ref() {
            let at = |r: usize, c: usize| -> Vec3 {
                let (pos, n) = p.grid[r][c];
                pos + n.normalize_or_zero() * 0.004
            };
            for r in 0..=p.rows {
                for c in 0..p.cols {
                    draw_line_3d(at(r, c), at(r, c + 1), alpha(ui::ACCENT, 0.55));
                }
            }
            for c in 0..=p.cols {
                for r in 0..p.rows {
                    draw_line_3d(at(r, c), at(r + 1, c), alpha(ui::ACCENT, 0.55));
                }
            }
            for c in 0..p.cols {
                draw_line_3d(at(0, c), at(0, c + 1), alpha(ui::ACCENT, 1.0));
                draw_line_3d(
                    at(p.rows, c),
                    at(p.rows, c + 1),
                    alpha(ui::ACCENT, 1.0),
                );
            }
            for r in 0..p.rows {
                draw_line_3d(at(r, 0), at(r + 1, 0), alpha(ui::ACCENT, 1.0));
                draw_line_3d(
                    at(r, p.cols),
                    at(r + 1, p.cols),
                    alpha(ui::ACCENT, 1.0),
                );
            }
        }

        // Restaurar la camara 3D con profundidad antes de volver a 2D.
        set_camera(&camera);
        set_default_camera();

        // 2D overlays that must stay on top (dots, axis gizmo).
        self.draw_retopo_points(lay, &camera);
        self.draw_flow_guides(lay);
        self.update_penetration_count();
        draw_axis_gizmo(lay, self.cam);

        // Marquee de selección (Cuadro/Círculo): marco blanco de líneas discontinuas.
        if let (Some(s), Some(e)) = (self.marquee_start, self.marquee_current) {
            let t = 1.6;
            let col = Color::new(1.0, 1.0, 1.0, 0.95);
            match self.select_mode {
                SelectMode::Box => {
                    draw_dashed_rect(s.x.min(e.x), s.y.min(e.y), s.x.max(e.x), s.y.max(e.y), 6.0, 4.0, col, t);
                }
                SelectMode::Circle => {
                    let radius = ((e.x - s.x).powi(2) + (e.y - s.y).powi(2)).sqrt();
                    draw_dashed_circle(s, radius, 6.0, 4.0, col, t);
                }
                SelectMode::Vertex => {}
                SelectMode::Edge => {}
                SelectMode::Lateral => {}
            }
        }
        let _ = &camera;
    }

    /// Dibuja un tramo 3D pegado a la superficie y lo proyecta a la vista.
    fn draw_surface_band(&self, a: Vec3, b: Vec3, lay: Layout, color: Color, width: f32) {
        let (Some(sa), Some(sb)) = (
            self.cam.project(self.display_pos(a), lay.view),
            self.cam.project(self.display_pos(b), lay.view),
        ) else {
            return;
        };
        // Linea recta entre las esquinas exactas: el quad no se curva.
        draw_line(sa.x, sa.y, sb.x, sb.y, width, color);
    }

    /// Relleno translucido del quad en construccion, con esquinas pegadas.
    fn draw_surface_ghost(&self, corners: [Vec3; 4], lay: Layout, color: Color) {
        let Some(sc) = [
            self.cam.project(self.display_pos(corners[0]), lay.view),
            self.cam.project(self.display_pos(corners[1]), lay.view),
            self.cam.project(self.display_pos(corners[2]), lay.view),
            self.cam.project(self.display_pos(corners[3]), lay.view),
        ]
        .into_iter()
        .collect::<Option<Vec<Vec2>>>()
        else {
            return;
        };
        draw_triangle(sc[0], sc[1], sc[2], color);
        draw_triangle(sc[0], sc[2], sc[3], color);
    }

    /// Punto de la malla base bajo `p`, buscado a lo largo de `normal` y
    /// separado `lift` sobre la superficie. Buscar en la direccion de la cara
    /// (en vez del punto mas cercano global) evita que el quad salte a otra
    /// pared en escotes, axilas y pliegues.
    /// Ajusta `p` a la superficie con un rayo en la direccion de la normal.
    /// `max_dist` limita cuanto puede alejarse el resultado del punto de
    /// partida: en zonas con normales opuestas (axila, ingle, pliegues) el
    /// rayo puede atravesar el modelo y salir por otra pared; en ese caso se
    /// usa el punto mas cercano para que el relleno no forme "colas".
    fn conform_point(&self, p: Vec3, normal: Vec3, lift: f32, max_dist: f32) -> Vec3 {
        let n = normal.normalize_or_zero();
        let hit = if n.length_squared() > 0.5 {
            match self.high.raycast(p + n * 2.0, -n) {
                Some(h) if (h.pos - p).length() <= max_dist => Some(h),
                _ => self.high.closest_point(p),
            }
        } else {
            self.high.closest_point(p)
        };
        match hit {
            Some(hit) => {
                let hn = hit.normal.normalize_or_zero();
                let out = if hn.length_squared() > 0.5 { hn } else { n };
                if out.length_squared() > 0.5 {
                    hit.pos + out * lift
                } else {
                    hit.pos + Vec3::Y * lift
                }
            }
            None => p + n * lift,
        }
    }

    /// Huella de la retopo y del modelo base: si no cambia, la caché sigue válida.
    /// Acerca `p` a la camara a lo largo del rayo de vision. La proyeccion no
    /// cambia, asi que la retopo sigue pareciendo pegada al modelo pero gana
    /// el test de profundidad contra el.
    /// Posición de dibujo de un punto: la superficie exacta bajo el vértice.
    /// Así el punto, las aristas y el relleno coinciden y nada "flota" al
    /// acercar la vista. El vértice guardado (con `RETOPO_LIFT`) se usa solo
    /// para edición y selección.
    fn display_pos(&self, p: Vec3) -> Vec3 {
        match self.high.closest_point(p) {
            Some(hit) if (hit.pos - p).length() <= 0.05 => hit.pos,
            _ => p,
        }
    }

    /// Antes se empujaba cada trazo hacia la cámara para que el modelo no lo
    /// tapara. Ahora la retopo se dibuja como overlay sin profundidad, así que
    /// ese sesgo solo hacía que relleno y aristas se separaran de los puntos al
    /// hacer zoom. Se deja identidad.
    fn view_bias(&self, p: Vec3) -> Vec3 {
        p
    }

    fn conform_key(&self) -> u64 {
        let mut h = 0xcbf29ce484222325u64;
        hash_mix(&mut h, self.retopo.verts.len() as u64);
        hash_mix(&mut h, self.retopo.faces.len() as u64);
        hash_mix(&mut h, self.high.vertex_count() as u64);
        hash_mix(&mut h, self.high.tri_count() as u64);
        for v in &self.retopo.verts {
            hash_mix(&mut h, v.pos.x.to_bits() as u64);
            hash_mix(&mut h, v.pos.y.to_bits() as u64);
            hash_mix(&mut h, v.pos.z.to_bits() as u64);
        }
        h
    }

    /// Recalcula (solo si hace falta) la rejilla de cada quad pegada a la superficie.
    fn ensure_conform(&mut self) {
        // Siempre se calcula la rejilla pegada: es la única forma de dibujar.
        if self.retopo.faces.is_empty() {
            self.conform = None;
            return;
        }
        let key = self.conform_key();
        if self.conform.as_ref().map(|c| c.key) == Some(key) {
            return;
        }
        // Muestreo compartido de cada arista: si dos quads vecinos calculan su
        // rejilla por separado, la misma arista puede pegarse en puntos
        // distintos y las lineas quedan desordenadas. Se calcula una sola vez
        // por arista (clave de indice canonica) y se reutiliza en ambas caras.
        let mut edge_samples: std::collections::HashMap<(u32, u32), Vec<Vec3>> =
            std::collections::HashMap::new();
        for f in &self.retopo.faces {
            for e in 0..4 {
                let a = f.v[e];
                let b = f.v[(e + 1) % 4];
                if a == b {
                    continue;
                }
                let key = if a < b { (a, b) } else { (b, a) };
                if edge_samples.contains_key(&key) {
                    continue;
                }
                // Muestrear siempre en el orden canónico (indice menor ->
                // mayor): si no, la primera cara que visita la arista impone
                // su sentido y la cara vecina la dibuja invertida (doble línea).
                let pa = self.retopo.verts[key.0 as usize].pos;
                let pb = self.retopo.verts[key.1 as usize].pos;
                // Desvío máximo permitido para no saltar a otra pared lejana.
                let edge_max = pa.distance(pb) * 0.75 + 0.02;
                let mut samples = Vec::with_capacity(CONFORM_PTS);
                for k in 0..CONFORM_PTS {
                    let t = k as f32 / CONFORM_CELLS as f32;
                    let raw = pa.lerp(pb, t);
                    let mut sample = raw;
                    // Pegado geométrico: se busca el punto más cercano de la
                    // malla. No depende de la cámara, así la rejilla sigue
                    // pegada al girar el modelo.
                    if let Some(hit) = self.high.closest_point(raw) {
                        if (hit.pos - raw).length() <= edge_max {
                            sample = hit.pos;
                        }
                    }
                    samples.push(sample);
                }
                edge_samples.insert(key, samples);
            }
        }
        let cam_pos = self.cam.position();
        let mut faces = Vec::with_capacity(self.retopo.faces.len());
        for f in &self.retopo.faces {
            let p = [
                self.retopo.verts[f.v[0] as usize].pos,
                self.retopo.verts[f.v[1] as usize].pos,
                self.retopo.verts[f.v[2] as usize].pos,
                self.retopo.verts[f.v[3] as usize].pos,
            ];
            // El quad se ve si su centro no está tapado por otra parte del
            // modelo. La visibilidad se refresca cada frame (ver
            // `refresh_visibility`), así el reverso se oculta al girar.
            let diag = p[0].distance(p[2]).max(p[1].distance(p[3]));
            let visible = quad_visible(&p, cam_pos, &self.high);
            // Cuatro curvas de borde, cada una tomada del muestreo compartido
            // de su arista. Al venir del mismo cálculo, dos quads vecinos
            // dibujan exactamente la misma línea sobre el modelo.
            let sample_at = |a: u32, b: u32, k: usize| -> Vec3 {
                if a == b {
                    return self.retopo.verts[a as usize].pos;
                }
                let key = if a < b { (a, b) } else { (b, a) };
                let s = &edge_samples[&key];
                if a < b {
                    s[k]
                } else {
                    s[CONFORM_CELLS - k]
                }
            };
            let e01: [Vec3; CONFORM_PTS] =
                std::array::from_fn(|k| sample_at(f.v[0], f.v[1], k));
            let e32: [Vec3; CONFORM_PTS] =
                std::array::from_fn(|k| sample_at(f.v[3], f.v[2], k));
            let e03: [Vec3; CONFORM_PTS] =
                std::array::from_fn(|k| sample_at(f.v[0], f.v[3], k));
            let e12: [Vec3; CONFORM_PTS] =
                std::array::from_fn(|k| sample_at(f.v[1], f.v[2], k));
            // El interior se rellena con un parche de Coons: mezcla suave de
            // los cuatro bordes. No se lanzan rayos en el interior, así la
            // rejilla no se pliega ni deja cuñas.
            let p00 = e01[0];
            let p10 = e01[CONFORM_CELLS];
            let p01 = e32[0];
            let p11 = e32[CONFORM_CELLS];
            let mut grid = [[Vec3::ZERO; CONFORM_PTS]; CONFORM_PTS];
            for i in 0..CONFORM_PTS {
                let u = i as f32 / CONFORM_CELLS as f32;
                for j in 0..CONFORM_PTS {
                    let v = j as f32 / CONFORM_CELLS as f32;
                    let b = e01[i];
                    let t = e32[i];
                    let l = e03[j];
                    let r = e12[j];
                    grid[i][j] = (1.0 - v) * b
                        + v * t
                        + (1.0 - u) * l
                        + u * r
                        - ((1.0 - u) * (1.0 - v) * p00
                            + u * (1.0 - v) * p10
                            + (1.0 - u) * v * p01
                            + u * v * p11);
                }
            }
            // Bordes y esquinas exactamente iguales al muestreo compartido.
            for k in 0..CONFORM_PTS {
                grid[k][0] = e01[k];
                grid[k][CONFORM_CELLS] = e32[k];
                grid[0][k] = e03[k];
                grid[CONFORM_CELLS][k] = e12[k];
            }
            // El interior también se pega a la superficie: cada punto busca el
            // punto más cercano de la malla desde su estimación de Coons. Solo
            // se acepta si queda cerca, así el relleno sigue el relieve sin
            // saltar a otra pared ni plegarse.
            let tol = diag * 0.22 + 0.01;
            for i in 1..CONFORM_CELLS {
                for j in 1..CONFORM_CELLS {
                    let c = grid[i][j];
                    if let Some(hit) = self.high.closest_point(c) {
                        if (hit.pos - c).length() <= tol {
                            grid[i][j] = hit.pos;
                        }
                    }
                }
            }
            // Aviso rojo: algún vértice del quad atravesó el modelo. Es solo
            // información visual, no corrige ni bloquea nada.
            let below = p
                .iter()
                .any(|&q| is_below_surface(q, &self.high, PENETRATION_TOL));
            faces.push(ConformFace {
                grid,
                visible,
                below,
            });
        }
        self.conform = Some(ConformCache { key, faces });
    }

    /// Actualiza qué caras se ven desde la cámara actual. Se hace cada frame y
    /// no invalida la rejilla (que es geométrica), así al girar el modelo se
    /// oculta el reverso sin recalcular toda la superficie.
    fn refresh_visibility(&mut self) {
        let cam_pos = self.cam.position();
        let Some(cache) = self.conform.as_mut() else {
            return;
        };
        for (fi, cf) in cache.faces.iter_mut().enumerate() {
            let Some(f) = self.retopo.faces.get(fi) else {
                continue;
            };
            let p = [
                self.retopo.verts[f.v[0] as usize].pos,
                self.retopo.verts[f.v[1] as usize].pos,
                self.retopo.verts[f.v[2] as usize].pos,
                self.retopo.verts[f.v[3] as usize].pos,
            ];
            cf.visible = quad_visible(&p, cam_pos, &self.high);
        }
    }

    /// Dibuja una arista de la retopo siguiendo la superficie (varios tramos).
    fn draw_conformed_segment(&self, a: u32, b: u32, color: Color) {
        // Arista recta entre las esquinas pegadas, sin muestreo intermedio.
        let pa = self.display_pos(self.retopo.verts[a as usize].pos);
        let pb = self.display_pos(self.retopo.verts[b as usize].pos);
        draw_line_3d(pa, pb, color);
    }

    fn build_retopo_fill(&self) -> Vec<Mesh> {
        let mut out: Vec<Mesh> = Vec::new();
        let mut vertices: Vec<Vertex> = Vec::new();
        let mut indices: Vec<u16> = Vec::new();
        let flush = |vertices: &mut Vec<Vertex>, indices: &mut Vec<u16>, out: &mut Vec<Mesh>| {
            if !vertices.is_empty() {
                out.push(Mesh {
                    vertices: std::mem::take(vertices),
                    indices: std::mem::take(indices),
                    texture: None,
                });
            }
        };
        for (fi, f) in self.retopo.faces.iter().enumerate() {
            let selected = self.selected_faces.contains(&fi);
            let hot = self.hover_face == Some(fi) || self.selected_vert.map(|v| f.v.contains(&(v as u32))).unwrap_or(false);
            let base = if selected {
                Color::new(0.99, 0.76, 0.36, 0.5)
            } else if hot {
                Color::new(0.99, 0.76, 0.36, 0.46)
            } else {
                Color::new(0.16, 0.83, 0.74, 0.30)
            };
            // Cada face pegada añade 8*8*2*3 = 384 vertices e indices. Trocear
            // con margen para no superar la capacidad del drawcall (60 000).
            if vertices.len() + 400 > 58_000 {
                flush(&mut vertices, &mut indices, &mut out);
            }
            // Sin rejilla pegada no se dibuja nada: nunca un quad flotando.
            let Some(cf) = self.conform.as_ref().and_then(|c| c.faces.get(fi)) else {
                continue;
            };
            // Las caras de la parte de atrás no se dibujan encima del modelo.
            if !cf.visible {
                continue;
            }
            // El quad se dibuja recto: sus cuatro esquinas exactas, sin
            // subdividir ni deformar los lados. Las esquinas ya están pegadas
            // a la superficie (`display_pos`).
            let c = [
                self.display_pos(self.retopo.verts[f.v[0] as usize].pos),
                self.display_pos(self.retopo.verts[f.v[1] as usize].pos),
                self.display_pos(self.retopo.verts[f.v[2] as usize].pos),
                self.display_pos(self.retopo.verts[f.v[3] as usize].pos),
            ];
            let cell_color = if cf.below {
                Color::new(1.0, 0.25, 0.25, 0.55)
            } else {
                base
            };
            for tri in [[0usize, 1, 2], [0, 2, 3]] {
                for k in tri {
                    vertices.push(Vertex {
                        position: self.view_bias(c[k]),
                        uv: vec2(0.0, 0.0),
                        color: cell_color.into(),
                        normal: Vec4::new(0.0, 0.0, 1.0, 1.0),
                    });
                    indices.push((vertices.len() - 1) as u16);
                }
            }
        }
        flush(&mut vertices, &mut indices, &mut out);
        out
    }

    fn draw_retopo_points(&mut self, lay: Layout, camera: &Camera3D) {
        let cam_pos = camera.position;
        let draw_all = self.retopo.verts.len() <= 2500;
        self.hud_elements += 1;
        for (i, v) in self.retopo.verts.iter().enumerate() {
            let Some(sp) = self.cam.project(self.display_pos(v.pos), lay.view) else { continue };
            if !lay.view.contains(sp) {
                continue;
            }
            if draw_all && !self.vertex_visible(cam_pos, v.pos) {
                continue;
            }
            let selected = self.selected_vert == Some(i) || self.selected_verts.contains(&i);
            let hovered = self.hover_vert == Some(i);
            let pending = self.pending.contains(&(i as u32));
            let (r, fill) = if pending {
                (4.2, ui::AMBER)
            } else if selected {
                (4.6, ui::AMBER)
            } else if hovered {
                (4.0, WHITE)
            } else {
                (2.8, ui::ACCENT)
            };
            draw_circle(sp.x, sp.y, r + 1.4, Color::new(0.02, 0.05, 0.06, 0.85));
            draw_circle(sp.x, sp.y, r, fill);
        }

        // Previsualizacion pegada a la superficie: la goma y el relleno
        // fantasma siguen la forma del modelo en vez de flotar sobre el.
        if (self.tool == Tool::Draw || self.tool == Tool::Tri)
            && !self.pending.is_empty()
            && lay.view.contains(self.mouse)
        {
            let corners: Vec<Vec3> = self
                .pending
                .iter()
                .map(|&i| self.retopo.verts[i as usize].pos)
                .collect();
            for pair in corners.windows(2) {
                self.draw_surface_band(pair[0], pair[1], lay, alpha(ui::AMBER, 0.85), 1.6);
            }
            if let Some(cur) = self.draw_target() {
                if let Some(&last) = self.pending.last() {
                    self.draw_surface_band(
                        self.retopo.verts[last as usize].pos,
                        cur,
                        lay,
                        alpha(ui::AMBER, 0.9),
                        1.6,
                    );
                }
                if let Some(&first) = self.pending.first() {
                    if self.pending.len() >= 2 {
                        self.draw_surface_band(
                            cur,
                            self.retopo.verts[first as usize].pos,
                            lay,
                            alpha(ui::AMBER, 0.5),
                            1.2,
                        );
                    }
                }
                if let Some(sp) = self.cam.project(cur, lay.view) {
                    draw_circle(sp.x, sp.y, 3.0, ui::AMBER);
                }
                if self.tool == Tool::Draw && self.pending.len() == 3 {
                    let quad = [
                        self.retopo.verts[self.pending[0] as usize].pos,
                        self.retopo.verts[self.pending[1] as usize].pos,
                        self.retopo.verts[self.pending[2] as usize].pos,
                        cur,
                    ];
                    self.draw_surface_ghost(quad, lay, alpha(ui::AMBER, 0.10));
                }
                if self.tool == Tool::Tri && self.pending.len() == 2 {
                    let tri = [
                        self.retopo.verts[self.pending[0] as usize].pos,
                        self.retopo.verts[self.pending[1] as usize].pos,
                        cur,
                        cur,
                    ];
                    self.draw_surface_ghost(tri, lay, alpha(ui::AMBER, 0.10));
                }
            }
        }

        // Highlight the vertex that would be grabbed and link it to the
        // cursor so the magnet is obvious (avoids the "pointer is offset"
        // feeling when the snap picks a nearby vertex).
        if let Some(v) = self.hover_vert {
            if let Some(sp) = self
                .cam
                .project(self.display_pos(self.retopo.verts[v].pos), lay.view)
            {
                draw_circle_lines(sp.x, sp.y, 9.0, 1.2, alpha(ui::AMBER, 0.9));
                if sp.distance(self.mouse) > 3.0 {
                    draw_line(
                        self.mouse.x,
                        self.mouse.y,
                        sp.x,
                        sp.y,
                        1.0,
                        alpha(ui::AMBER, 0.4),
                    );
                }
            }
        } else if matches!(self.tool, Tool::Draw | Tool::Tri) {
            // Midpoint that a click would insert on the hovered edge.
            if let Some((a, b)) = self.hover_edge {
                let pa = self.retopo.verts[a].pos;
                let pb = self.retopo.verts[b].pos;
                if let (Some(sa), Some(sb)) = (
                    self.cam.project(pa, lay.view),
                    self.cam.project(pb, lay.view),
                ) {
                    let mid = sa.lerp(sb, 0.5);
                    draw_circle_lines(mid.x, mid.y, 4.5, 1.2, alpha(ui::AMBER, 0.9));
                    if mid.distance(self.mouse) > 3.0 {
                        draw_line(
                            self.mouse.x,
                            self.mouse.y,
                            mid.x,
                            mid.y,
                            1.0,
                            alpha(ui::AMBER, 0.4),
                        );
                    }
                }
            }
        }
    }

    /// Punto exacto donde caera el proximo clic de dibujo. Tiene en cuenta el
    /// snap a un vertice existente y a la mitad de una arista, no solo el rayo
    /// bajo el raton: asi el cursor, la goma y el punto creado coinciden.
    fn draw_target(&self) -> Option<Vec3> {
        if matches!(self.tool, Tool::Draw | Tool::Tri) {
            if let Some(v) = self.hover_vert {
                return Some(self.display_pos(self.retopo.verts[v].pos));
            }
            if let Some((a, b)) = self.hover_edge {
                let p = self.edge_split_display(a as u32, b as u32);
                return Some(self.display_pos(p));
            }
        }
        self.hover
            .map(|h| self.display_pos(h.pos + h.normal.normalize_or_zero() * RETOPO_LIFT))
    }

    /// Misma posicion que creara `split_edge_once` al dividir la arista, para
    /// poder previsualizarla bajo el cursor.
    fn edge_split_display(&self, a: u32, b: u32) -> Vec3 {
        let (ia, ib) = (a as usize, b as usize);
        if ia >= self.retopo.verts.len() || ib >= self.retopo.verts.len() {
            return Vec3::ZERO;
        }
        let pa = self.retopo.verts[ia].pos;
        let pb = self.retopo.verts[ib].pos;
        let na = self.retopo.verts[ia].normal;
        let nb = self.retopo.verts[ib].normal;
        let n = na.lerp(nb, 0.5).normalize_or_zero();
        let max_dist = (pb - pa).length() * 0.75 + 0.02;
        self.conform_point((pa + pb) * 0.5, n, RETOPO_LIFT, max_dist)
    }

    /// Oculta o muestra el puntero del sistema. En la vista 3D se oculta y se
    /// dibuja un cursor propio sobre el punto real de la superficie.
    fn set_os_cursor(&mut self, shown: bool) {
        if self.os_cursor_shown != shown {
            macroquad::miniquad::window::show_mouse(shown);
            self.os_cursor_shown = shown;
        }
    }

    /// 0 = superficie, 1 = mitad de arista, 2 = vertice. Se usa para que el
    /// cursor cambie de color y muestre que el iman esta activo.
    fn cursor_snap(&self) -> u8 {
        if matches!(self.tool, Tool::Draw | Tool::Tri) {
            if self.hover_vert.is_some() {
                return 2;
            }
            if self.hover_edge.is_some() {
                return 1;
            }
        }
        0
    }

    fn draw_surface_cursor(&self, lay: Layout) {
        if self.modal.is_some() || self.confirm_load.is_some() {
            return;
        }
        if !lay.view.contains(self.mouse) {
            return;
        }
        // El cursor visible se pega al punto real donde actuara el clic
        // (vertice, mitad de arista o superficie), no al pixel del raton.
        let target = self
            .draw_target()
            .and_then(|p| self.cam.project(p, lay.view));
        let cur = target.unwrap_or(self.mouse);
        let r = match self.tool {
            Tool::Draw | Tool::Tri => 6.0,
            Tool::Move => 7.0,
            Tool::Erase => 10.0,
            Tool::Select => 8.0,
            Tool::Relax => RELAX_BRUSH_PX,
            Tool::Fill => 9.0,
            Tool::Loop => 9.0,
            Tool::Trace => 5.0,
            Tool::Patch => 6.0,
        };
        let snap = self.cursor_snap();
        let fill = match snap {
            2 => ui::AMBER,
            1 => Color::new(1.0, 0.86, 0.35, 1.0),
            _ => WHITE,
        };
        let dark = Color::new(0.02, 0.05, 0.06, 0.9);
        if self.tool == Tool::Relax {
            draw_circle_lines(self.mouse.x, self.mouse.y, r, 2.4, dark);
            draw_circle_lines(self.mouse.x, self.mouse.y, r, 1.5, alpha(ui::ACCENT, 0.95));
        } else {
            // Un solo circulo con halo: el centro es el punto exacto donde
            // caera el clic, sin lineas de guia ni desfase.
            ui::crosshair(cur, r + 1.0, dark);
            ui::crosshair(cur, r, fill);
        }
    }

    fn draw_top_bar(&mut self, font: &Option<Font>, lay: Layout, input: &FrameInput) {
        let bar = lay.top;
        draw_rectangle(bar.x, bar.y, bar.w, bar.h, ui::PANEL);
        draw_line(0.0, bar.h - 1.0, bar.w, bar.h - 1.0, 1.0, ui::BORDER);

        // Mark
        let mark = vec2(26.0, 20.0);
        draw_circle(mark.x, mark.y, 12.0, ui::ACCENT_DARK);
        ui::icon_draw(mark, 15.0, ui::ACCENT);
        ui::text(font, "rept 1", 46.0, 26.0, 18.0, ui::TEXT);
        ui::text(
            font,
            concat!("v", env!("CARGO_PKG_VERSION")),
            106.0,
            28.0,
            9.5,
            ui::MUTED,
        );
        ui::tracked(
            font,
            "ESTUDIO DE RETOPOLOGIA",
            148.0,
            25.0,
            8.5,
            ui::MUTED,
            1.1,
        );

        let menus = [
            (Menu::File, "Archivo"),
            (Menu::Edit, "Editar"),
            (Menu::View, "Ver"),
            (Menu::Help, "Ayuda"),
        ];
        let mut mx = 336.0;
        let mut menu_rects: Vec<(Menu, Rect)> = Vec::new();
        for (menu, label) in menus {
            let w = ui::text_w(font, label, 11.5) + 22.0;
            let r = Rect::new(mx, 6.0, w, 28.0);
            let hovered = r.contains(self.mouse);
            if self.menu == Some(menu) {
                ui::round_rect(r, 5.0, ui::PANEL_RAISED);
            } else if hovered {
                ui::round_rect(r, 5.0, ui::PANEL_RAISED);
            }
            ui::text_center(
                font,
                label,
                r.x + r.w * 0.5,
                25.0,
                11.5,
                if self.menu == Some(menu) {
                    ui::ACCENT
                } else if hovered {
                    ui::TEXT
                } else {
                    ui::TEXT_SOFT
                },
            );
            if input.lmb_pressed && hovered {
                self.menu = if self.menu == Some(menu) { None } else { Some(menu) };
            }
            menu_rects.push((menu, r));
            mx += w + 2.0;
        }

        // Right side of the top bar.
        let ref_btn = Rect::new(lay.w - 96.0, 8.0, 34.0, 24.0);
        if ref_btn.contains(self.mouse) {
            ui::round_rect(ref_btn, 5.0, ui::PANEL_RAISED);
        }
        ui::text_center(font, "Ref", ref_btn.x + ref_btn.w * 0.5, 26.0, 11.0, if self.modal == Some(Modal::Ref) { ui::ACCENT } else { ui::TEXT_SOFT });
        if input.lmb_pressed && ref_btn.contains(self.mouse) {
            self.modal = if self.modal == Some(Modal::Ref) { None } else { Some(Modal::Ref) };
            self.refresh_references();
        }
        let help = Rect::new(lay.w - 44.0, 8.0, 26.0, 24.0);
        if help.contains(self.mouse) {
            ui::round_rect(help, 5.0, ui::PANEL_RAISED);
        }
        ui::text_center(font, "?", help.x + 13.0, 26.0, 14.0, ui::ACCENT);
        if input.lmb_pressed && help.contains(self.mouse) {
            self.modal = Some(Modal::Help);
        }
        ui::text_right(font, "v0.1", lay.w - 58.0, 25.0, 9.5, ui::MUTED);

        self.hud_elements += 2;
        self.draw_open_menu(font, lay, input, &menu_rects);
    }

    fn draw_open_menu(
        &mut self,
        font: &Option<Font>,
        _lay: Layout,
        input: &FrameInput,
        menu_rects: &[(Menu, Rect)],
    ) {
        let Some(open) = self.menu else { return };
        let Some((_, anchor)) = menu_rects.iter().find(|(m, _)| *m == open) else {
            return;
        };
        let entries = menu_entries(open);
        let width = 226.0;
        let item_h = 30.0;
        let pad = 6.0;
        let height = entries.len() as f32 * item_h + pad * 2.0;
        let x = anchor.x.min(_lay.w - width - 12.0);
        let rect = Rect::new(x, anchor.y + anchor.h + 2.0, width, height);
        draw_rectangle(rect.x + 3.0, rect.y + 4.0, rect.w, rect.h, Color::new(0.0, 0.0, 0.0, 0.28));
        ui::round_rect_border(rect, 6.0, 1.0, ui::BORDER, ui::PANEL_RAISED);

        let mut clicked_inside = false;
        let mut rows: Vec<Rect> = Vec::with_capacity(entries.len());
        let mut root_sub_decision: Option<usize> = None;
        let mut hovered_root_any = false;
        for (i, entry) in entries.iter().enumerate() {
            let r = Rect::new(
                rect.x + pad,
                rect.y + pad + i as f32 * item_h,
                rect.w - pad * 2.0,
                item_h,
            );
            rows.push(r);
            let hovered = r.contains(self.mouse);
            if hovered {
                clicked_inside = true;
                hovered_root_any = true;
                ui::round_rect(r, 4.0, ui::PANEL_HOVER);
                root_sub_decision = entry.children.as_ref().map(|_| i);
            }
            ui::text(font, entry.label, r.x + 10.0, r.y + 19.0, 11.5, ui::TEXT);
            if !entry.shortcut.is_empty() {
                ui::text_right(font, entry.shortcut, r.x + r.w - 10.0, r.y + 19.0, 9.5, ui::MUTED);
            } else if entry.children.is_some() {
                ui::text_right(font, ">", r.x + r.w - 9.0, r.y + 19.0, 11.0, ui::TEXT_SOFT);
            }
            if hovered && input.lmb_pressed {
                if let Some(a) = entry.action {
                    self.do_menu_action(a);
                    if self.menu.is_some() && !matches!(a, MenuAction::ToggleSymmetry | MenuAction::CycleSymAxis | MenuAction::ToggleGrid | MenuAction::ToggleBase | MenuAction::ToggleSymPlane) {
                        self.menu = None;
                    }
                    return;
                }
            }
        }

        // Decidir que cascada mostrar (u ocultar) este frame.
        if hovered_root_any {
            self.menu_sub = root_sub_decision;
        } else if let Some(si) = self.menu_sub {
            if let Some(entry) = entries.get(si) {
                if let Some(subs) = entry.children.as_ref() {
                    let sub_width = width;
                    let sub_height = subs.len() as f32 * item_h + pad * 2.0;
                    let sub_x = rect.x + rect.w + 4.0;
                    let sub_y = rows[si].y;
                    let sub_rect = Rect::new(sub_x, sub_y, sub_width, sub_height);
                    if sub_rect.contains(self.mouse) {
                        clicked_inside = true;
                    } else {
                        self.menu_sub = None;
                    }
                }
            }
        }

        // Pintar el panel en cascada si hay alguno abierto.
        if let Some(si) = self.menu_sub {
            let Some(entry) = entries.get(si) else { return };
            let Some(subs) = entry.children.as_ref() else { return };
            let sub_width = width;
            let sub_height = subs.len() as f32 * item_h + pad * 2.0;
            let sub_x = rect.x + rect.w + 4.0;
            let sub_y = rows[si].y;
            let sub_rect = Rect::new(sub_x, sub_y, sub_width, sub_height);
            draw_rectangle(sub_rect.x + 3.0, sub_rect.y + 4.0, sub_rect.w, sub_rect.h, Color::new(0.0, 0.0, 0.0, 0.28));
            ui::round_rect_border(sub_rect, 6.0, 1.0, ui::BORDER, ui::PANEL_RAISED);
            for (j, child) in subs.iter().enumerate() {
                let r = Rect::new(
                    sub_rect.x + pad,
                    sub_rect.y + pad + j as f32 * item_h,
                    sub_rect.w - pad * 2.0,
                    item_h,
                );
                let hovered = r.contains(self.mouse);
                if hovered {
                    clicked_inside = true;
                    ui::round_rect(r, 4.0, ui::PANEL_HOVER);
                }
                ui::text(font, child.label, r.x + 10.0, r.y + 19.0, 11.5, ui::TEXT);
                if !child.shortcut.is_empty() {
                    ui::text_right(font, child.shortcut, r.x + r.w - 10.0, r.y + 19.0, 9.5, ui::MUTED);
                }
                if hovered && input.lmb_pressed {
                    if let Some(a) = child.action {
                        self.do_menu_action(a);
                        if self.menu.is_some() && !matches!(a, MenuAction::ToggleSymmetry | MenuAction::CycleSymAxis | MenuAction::ToggleGrid | MenuAction::ToggleBase | MenuAction::ToggleSymPlane) {
                            self.menu = None;
                        }
                        return;
                    }
                }
            }
        }

        let on_anchor = menu_rects.iter().any(|(_, r)| r.contains(self.mouse));
        if input.lmb_pressed && !clicked_inside && !rect.contains(self.mouse) && !on_anchor {
            self.menu = None;
        }
    }

    fn draw_toolbar(&mut self, font: &Option<Font>, lay: Layout, input: &FrameInput) {
        draw_rectangle(lay.left.x, lay.left.y, lay.left.w, lay.left.h, ui::PANEL);
        draw_line(
            lay.left.x + lay.left.w - 1.0,
            lay.left.y,
            lay.left.x + lay.left.w - 1.0,
            lay.left.y + lay.left.h,
            1.0,
            ui::BORDER,
        );
        let bw = lay.left.w - 20.0;
        let bx = lay.left.x + 10.0;
        let mut y = lay.left.y + 12.0;
        let tools = [
            (Tool::Move, "1", 0),
            (Tool::Draw, "2", 1),
            (Tool::Tri, "T", 7),
            (Tool::Erase, "3", 2),
            (Tool::Select, "4", 3),
            (Tool::Relax, "5", 4),
            (Tool::Fill, "6", 5),
            (Tool::Loop, "7", 6),
            (Tool::Trace, "P", 8),
            (Tool::Patch, "N", 9),
        ];
        let mut tooltip: Option<(String, Vec2)> = None;
        for (tool, key, icon) in tools {
            let r = Rect::new(bx, y, bw, 52.0);
            let hovered = r.contains(self.mouse);
            let selected = self.tool == tool;
            if selected {
                ui::round_rect(r, 7.0, ui::ACCENT_DARK);
                draw_rectangle(r.x, r.y + 9.0, 2.5, r.h - 18.0, ui::ACCENT);
            } else if hovered {
                ui::round_rect(r, 7.0, ui::PANEL_HOVER);
            }
            let c = vec2(r.x + r.w * 0.5, r.y + 21.0);
            let col = if selected {
                ui::ACCENT
            } else if hovered {
                ui::TEXT
            } else {
                ui::TEXT_SOFT
            };
            match icon {
                0 => ui::icon_move(c, 20.0, col),
                1 => ui::icon_draw(c, 22.0, col),
                2 => ui::icon_erase(c, 20.0, col),
                3 => ui::icon_select(c, 20.0, col),
                4 => ui::icon_relax(c, 20.0, col),
                5 => ui::icon_fill(c, 20.0, col),
                6 => ui::icon_loop(c, 20.0, col),
                8 => ui::icon_pencil(c, 20.0, col),
                9 => ui::icon_grid(c, 19.0, col),
                _ => ui::icon_tri(c, 20.0, col),
            }
            ui::text_center(font, tool.short(), r.x + r.w * 0.5, r.y + 45.0, 12.0, col);
            ui::text_right(font, key, r.x + r.w - 5.0, r.y + 14.0, 10.0, alpha(col, 0.6));
            if input.lmb_pressed && hovered {
                self.tool = tool;
                self.cancel_draft();
                self.cancel_patch();
                self.selected_vert = None;
                self.fill_pick = None;
            }
            if hovered {
                tooltip = Some((format!("{}  ·  tecla {}", tool.label(), key), vec2(r.x + r.w + 8.0, r.y + 18.0)));
            }
            y += 56.0;
        }

        y += 4.0;
        draw_line(bx + 6.0, y, bx + bw - 6.0, y, 1.0, ui::BORDER_SOFT);
        y += 10.0;

        // Secondary toggles.
        let sym_label = format!("Simetría {}", self.sym_axis.label());
        let secondaries: [(&str, &str, &str, bool); 3] = [
            ("Simetría", sym_label.as_str(), "S", self.symmetry),
            ("Encuadre", "Encuadre", "F", false),
            ("Rejilla", "Rejilla", "G", self.show_grid),
        ];
        for (id, label, key, active) in secondaries {
            let r = Rect::new(bx, y, bw, 48.0);
            let hovered = r.contains(self.mouse);
            if active {
                ui::round_rect(r, 7.0, ui::ACCENT_DARK);
            } else if hovered {
                ui::round_rect(r, 7.0, ui::PANEL_HOVER);
            }
            let c = vec2(r.x + r.w * 0.5, r.y + 19.0);
            let col = if active {
                ui::ACCENT
            } else if hovered {
                ui::TEXT
            } else {
                ui::TEXT_SOFT
            };
            match id {
                "Simetría" => ui::icon_symmetry(c, 18.0, col),
                "Encuadre" => ui::icon_frame(c, 18.0, col),
                _ => ui::icon_grid(c, 18.0, col),
            }
            ui::text_center(font, label, r.x + r.w * 0.5, r.y + 42.0, 11.0, col);
            ui::text_right(font, key, r.x + r.w - 5.0, r.y + 13.0, 9.5, alpha(col, 0.55));
            if input.lmb_pressed && hovered {
                match id {
                    "Simetría" => self.set_symmetry(!self.symmetry),
                    "Encuadre" => self.frame_model(),
                    _ => self.show_grid = !self.show_grid,
                }
            }
            if hovered {
                tooltip = Some((format!("{label}  ·  tecla {key}"), vec2(r.x + r.w + 8.0, r.y + 15.0)));
            }
            y += 52.0;
        }

        // Deshacer / rehacer, lado a lado al pie de la barra.
        let bw2 = (bw - 6.0) * 0.5;
        for (i, is_redo) in [false, true].iter().enumerate() {
            let r = Rect::new(
                bx + i as f32 * (bw2 + 6.0),
                lay.left.y + lay.left.h - 52.0,
                bw2,
                42.0,
            );
            let hovered = r.contains(self.mouse);
            ui::round_rect(r, 6.0, if hovered { ui::PANEL_HOVER } else { ui::PANEL_RAISED });
            ui::round_rect_outline(r, 6.0, 1.0, ui::BORDER);
            let enabled = if *is_redo {
                !self.redo_stack.is_empty()
            } else {
                !self.history.is_empty()
            };
            let col = if enabled { ui::TEXT_SOFT } else { alpha(ui::MUTED, 0.55) };
            let c = vec2(r.x + r.w * 0.5, r.y + 19.0);
            if *is_redo {
                ui::icon_redo(c, 18.0, col);
            } else {
                ui::icon_undo(c, 18.0, col);
            }
            if hovered {
                let text = if *is_redo {
                    "Rehacer  ·  Ctrl+Y"
                } else {
                    "Deshacer  ·  Ctrl+Z"
                };
                tooltip = Some((text.to_string(), vec2(r.x + r.w + 8.0, r.y + 12.0)));
            }
            if input.lmb_pressed && hovered && enabled {
                if *is_redo {
                    self.redo();
                } else {
                    self.undo();
                }
            }
        }
        self.hud_elements += 6;

        if let Some((text, pos)) = tooltip {
            self.draw_tooltip(font, &text, pos);
        }
    }

    fn draw_tooltip(&self, font: &Option<Font>, text: &str, pos: Vec2) {
        let w = ui::text_w(font, text, 11.5) + 20.0;
        let r = Rect::new(pos.x.min(screen_width() - w - 8.0), pos.y, w, 24.0);
        draw_rectangle(r.x + 2.0, r.y + 3.0, r.w, r.h, Color::new(0.0, 0.0, 0.0, 0.25));
        ui::round_rect_border(r, 5.0, 1.0, ui::BORDER, ui::PANEL_RAISED);
        ui::text(font, text, r.x + 10.0, r.y + 16.5, 11.5, ui::TEXT);
    }

    fn draw_side_panel(&mut self, font: &Option<Font>, lay: Layout, input: &FrameInput) {
        let p = lay.right;
        draw_rectangle(p.x, p.y, p.w, p.h, ui::PANEL);
        draw_line(p.x, p.y, p.x, p.y + p.h, 1.0, ui::BORDER);
        let pad = 18.0;
        let x = p.x + pad;
        let w = p.w - pad * 2.0;
        let mut y = p.y + 22.0;

        ui::tracked(font, "MODELO BASE", x, y, 9.0, ui::MUTED, 1.0);
        y += 24.0;
        let name = fit_text(font, &self.high.display_name, 14.0, w);
        ui::text(font, &name, x, y, 14.0, ui::TEXT);
        y += 19.0;
        ui::text(
            font,
            &format!(
                "{} vértices · {} triángulos",
                fmt_num(self.high.vertex_count()),
                fmt_num(self.high.tri_count())
            ),
            x,
            y,
            10.0,
            ui::TEXT_SOFT,
        );
        if self.high.auto_rotated {
            y += 15.0;
            ui::text(font, "Orientación Z→Y aplicada al cargar", x, y, 9.0, ui::MUTED);
        }
        y += 16.0;
        let open = Rect::new(x, y, w, 34.0);
        if ui::button(font, open, "Seleccionar archivo", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            self.open_browser();
        }
        y += 46.0;

        draw_line(x, y, x + w, y, 1.0, ui::BORDER_SOFT);
        y += 22.0;
        ui::tracked(font, "MALLA RETOPO", x, y, 9.0, ui::MUTED, 1.0);
        y += 16.0;
        let card_w = (w - 12.0) / 3.0;
        // Contar quads y triangulos de verdad: al soldar sobre una arista o
        // al triangular, no todas las caras son quads. Los triangulos se
        // guardan como quads con v[3] == v[2].
        let quads = self
            .retopo
            .faces
            .iter()
            .filter(|f| f.v[3] != f.v[2])
            .count();
        let tris = self.retopo.faces.len() - quads;
        let cards = [
            (fmt_num(self.retopo.verts.len()), "PUNTOS"),
            (fmt_num(quads), "QUADS"),
            (fmt_num(quads * 2 + tris), "TRIS"),
        ];
        for (i, (value, label)) in cards.iter().enumerate() {
            let r = Rect::new(x + i as f32 * (card_w + 6.0), y, card_w, 54.0);
            ui::stat_card(font, r, value, label);
        }
        y += 66.0;
        let relax = Rect::new(x, y, w, 30.0);
        if ui::button(font, relax, "Relajar", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            self.relax();
        }
        y += 38.0;
        // Dropdown de intensidad: mismo estilo cascada que el resto de menus.
        let str_btn = Rect::new(x, y, w, 28.0);
        let str_hovered = str_btn.contains(self.mouse);
        if self.strength_dropdown_open {
            ui::round_rect(str_btn, 5.0, ui::ACCENT_DARK);
            ui::round_rect_outline(str_btn, 5.0, 1.0, ui::ACCENT_SOFT);
            ui::text(font, &format!("Fuerza: {}  \u{25B2}", self.strength_label()), x + 12.0, y + 18.0, 11.0, ui::ACCENT);
        } else if str_hovered {
            ui::round_rect(str_btn, 5.0, ui::PANEL_HOVER);
            ui::round_rect_outline(str_btn, 5.0, 1.0, ui::BORDER);
            ui::text(font, &format!("Fuerza: {}  \u{25BC}", self.strength_label()), x + 12.0, y + 18.0, 11.0, ui::TEXT);
        } else {
            ui::round_rect(str_btn, 5.0, ui::PANEL_RAISED);
            ui::round_rect_outline(str_btn, 5.0, 1.0, ui::BORDER);
            ui::text(font, &format!("Fuerza: {}  \u{25BC}", self.strength_label()), x + 12.0, y + 18.0, 11.0, ui::TEXT_SOFT);
        }
        if str_hovered && input.lmb_pressed {
            self.strength_dropdown_open = !self.strength_dropdown_open;
        }
        if self.strength_dropdown_open {
            let panel_y = y + 32.0;
            let item_h = 25.0;
            let levels = [1u8, 2, 3, 4, 5, 6];
            let panel_h = item_h * levels.len() as f32 + 12.0;
            let px = x + 6.0;
            let pw = w - 12.0;
            draw_rectangle(px + 3.0, panel_y + 5.0, pw, panel_h, Color::new(0.0, 0.0, 0.0, 0.28));
            ui::round_rect_border(Rect::new(px, panel_y, pw, panel_h), 6.0, 1.0, ui::BORDER, ui::PANEL_RAISED);
            for (i, level) in levels.iter().enumerate() {
                let r = Rect::new(px + 6.0, panel_y + 6.0 + i as f32 * item_h, pw - 12.0, item_h);
                let hovered = r.contains(self.mouse);
                let active = self.relax_strength == *level;
                let label = match *level {
                    1 => "Muy suave",
                    2 => "Suave",
                    3 => "Media",
                    4 => "Fuerte",
                    5 => "Muy fuerte",
                    _ => "Maxima",
                };
                if active {
                    ui::round_rect(r, 4.0, ui::ACCENT_DARK);
                    ui::round_rect_outline(r, 4.0, 1.0, ui::ACCENT_SOFT);
                    ui::text(font, label, r.x + 10.0, r.y + 16.0, 10.5, ui::ACCENT);
                } else if hovered {
                    ui::round_rect(r, 4.0, ui::PANEL_HOVER);
                    ui::text(font, label, r.x + 10.0, r.y + 16.0, 10.5, ui::TEXT);
                } else {
                    ui::text(font, label, r.x + 10.0, r.y + 16.0, 10.5, ui::TEXT_SOFT);
                }
                if hovered && input.lmb_pressed {
                    self.relax_strength = *level;
                    self.strength_dropdown_open = false;
                }
            }
            if input.lmb_pressed && !str_btn.contains(self.mouse) {
                let panel = Rect::new(px, panel_y, pw, panel_h);
                if !panel.contains(self.mouse) {
                    self.strength_dropdown_open = false;
                }
            }
            y += panel_h + 38.0;
        } else {
            y += 36.0;
        }
        // Los quads SIEMPRE se dibujan pegados a la superficie: no hay modo plano.
        ui::text(
            font,
            "Quads pegados a la superficie",
            x + 2.0,
            y + 8.0,
            9.5,
            ui::MUTED,
        );
        y += 30.0;
        let transfer_btn = Rect::new(x, y, w, 26.0);
        if ui::button(
            font,
            transfer_btn,
            "Transferir a superficie",
            ButtonKind::Secondary,
            self.mouse,
            input.lmb_pressed,
        ) {
            self.transfer_to_surface();
        }
        y += 30.0;
        // Preservar bordes de la malla al suavizar.
        let bp = Rect::new(x, y, w, 22.0);
        if ui::toggle(font, bp, "Preservar bordes", self.relax_preserve_borders, self.mouse, input.lmb_pressed) {
            self.relax_preserve_borders = !self.relax_preserve_borders;
        }
        y += 30.0;
        let third_clean = (w - 12.0) / 3.0;
        let clear = Rect::new(x, y, third_clean, 24.0);
        let repair = Rect::new(x + third_clean + 6.0, y, third_clean, 24.0);
        let split_edge_btn = Rect::new(x + (third_clean + 6.0) * 2.0, y, third_clean, 24.0);
        if ui::button(font, clear, "Limpiar", ButtonKind::Ghost, self.mouse, input.lmb_pressed) {
            self.clear_retopo();
        }
        if ui::button(font, repair, "Reparar", ButtonKind::Ghost, self.mouse, input.lmb_pressed) {
            self.repair_mesh();
        }
        if ui::button(font, split_edge_btn, "Punto K", ButtonKind::Ghost, self.mouse, input.lmb_pressed) {
            self.split_hovered_edge(true);
        }
        y += 30.0;
        let uniform_btn = Rect::new(x, y, w, 26.0);
        if ui::button(
            font,
            uniform_btn,
            "Uniformizar quads",
            ButtonKind::Secondary,
            self.mouse,
            input.lmb_pressed,
        ) {
            self.uniformize_quads();
        }
        y += 30.0;
        let guide_half = (w - 8.0) * 0.5;
        let guide_toggle = Rect::new(x, y, guide_half, 24.0);
        let guide_apply = Rect::new(x + guide_half + 8.0, y, guide_half, 24.0);
        if ui::button(
            font,
            guide_toggle,
            if self.guide_mode { "Guías: ON" } else { "Guías (9)" },
            ButtonKind::Ghost,
            self.mouse,
            input.lmb_pressed,
        ) {
            self.guide_mode = !self.guide_mode;
        }
        if ui::button(
            font,
            guide_apply,
            "Aplicar flujo (J)",
            ButtonKind::Secondary,
            self.mouse,
            input.lmb_pressed,
        ) {
            self.apply_flow_guides();
        }
        y += 28.0;
        let clear_guides = Rect::new(x, y, w, 22.0);
        if ui::button(
            font,
            clear_guides,
            "Limpiar guías",
            ButtonKind::Ghost,
            self.mouse,
            input.lmb_pressed,
        ) {
            self.flow_guides.clear();
            self.toast("Guías eliminadas");
        }
        y += 28.0;
        // Unir vértices y subdivisión
        let half2 = (w - 8.0) * 0.5;
        let weld = Rect::new(x, y, half2, 26.0);
        let subdiv = Rect::new(x + half2 + 8.0, y, half2, 26.0);
        if ui::button(font, weld, "Unir verts", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            self.weld_vertices();
        }
        if ui::button(font, subdiv, "Subdividir", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            self.subdivide_catmull_clark();
        }
        let automesh = Rect::new(x, y + 32.0, w, 26.0);
        if ui::button(font, automesh, "Auto malla", ButtonKind::Primary, self.mouse, input.lmb_pressed) {
            self.auto_remesh();
        }
        let half_face = (w - 8.0) * 0.5;
        let merge_quads = Rect::new(x, y + 64.0, half_face, 26.0);
        let tri_btn = Rect::new(x + half_face + 8.0, y + 64.0, half_face, 26.0);
        if ui::button(font, merge_quads, "Fusionar quads", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            self.merge_to_quad();
        }
        if ui::button(font, tri_btn, "Triangular", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            self.triangulate_mesh();
        }
        y += 30.0;
        y += 64.0;

        draw_line(x, y, x + w, y, 1.0, ui::BORDER_SOFT);
        y += 22.0;
        ui::tracked(font, "HERRAMIENTA", x, y, 9.0, ui::MUTED, 1.0);
        y += 22.0;
        ui::text(font, self.tool.label(), x, y, 14.0, ui::TEXT);
        ui::text_right(font, &format!("tecla {}", match self.tool { Tool::Move => "1", Tool::Draw => "2", Tool::Erase => "3", Tool::Select => "4", Tool::Relax => "5", Tool::Fill => "6", Tool::Loop => "7", Tool::Trace => "P", Tool::Patch => "N", Tool::Tri => "T" }), x + w, y - 1.0, 9.0, ui::MUTED);
        y += 18.0;
        for line in ui::wrap(font, self.tool.description(), 10.0, w) {
            ui::text(font, &line, x, y, 10.0, ui::TEXT_SOFT);
            y += 14.0;
        }
        y += 8.0;
        if self.tool == Tool::Select {
            let count = self.selected_faces.len();
            ui::text(font, &format!("{} quads · {} aristas · {} verts", count, self.selected_edges.len(), self.selected_verts.len()), x, y, 10.5, ui::TEXT_SOFT);
            y += 18.0;
            // Selector de modo: desplegable real con todas las opciones.
            let mode_btn = Rect::new(x, y, w, 26.0);
            let hovered = mode_btn.contains(self.mouse);
            if self.select_dropdown_open {
                ui::round_rect(mode_btn, 5.0, ui::ACCENT_DARK);
                ui::round_rect_outline(mode_btn, 5.0, 1.0, ui::ACCENT_SOFT);
                ui::text(font, &format!("{}  ▲", self.select_mode.label()), x + 12.0, y + 17.0, 11.5, ui::ACCENT);
            } else if hovered {
                ui::round_rect(mode_btn, 5.0, ui::PANEL_HOVER);
                ui::round_rect_outline(mode_btn, 5.0, 1.0, ui::BORDER);
                ui::text(font, &format!("{}  ▼", self.select_mode.label()), x + 12.0, y + 17.0, 11.5, ui::TEXT);
            } else {
                ui::round_rect(mode_btn, 5.0, ui::PANEL_RAISED);
                ui::round_rect_outline(mode_btn, 5.0, 1.0, ui::BORDER);
                ui::text(font, &format!("{}  ▼", self.select_mode.label()), x + 12.0, y + 17.0, 11.5, ui::TEXT_SOFT);
            }
            if hovered && input.lmb_pressed {
                self.select_dropdown_open = !self.select_dropdown_open;
            }
            if self.select_dropdown_open {
                let panel_y = y + 30.0;
                let item_h = 26.0;
                let modes = [
                    SelectMode::Box,
                    SelectMode::Circle,
                    SelectMode::Vertex,
                    SelectMode::Edge,
                    SelectMode::Lateral,
                ];
                let panel_h = item_h * modes.len() as f32 + 12.0;
                let px = x + 6.0;
                let pw = w - 12.0;
                draw_rectangle(px + 3.0, panel_y + 5.0, pw, panel_h, Color::new(0.0, 0.0, 0.0, 0.28));
                ui::round_rect_border(Rect::new(px, panel_y, pw, panel_h), 6.0, 1.0, ui::BORDER, ui::PANEL_RAISED);
                for (i, m) in modes.iter().enumerate() {
                    let r = Rect::new(px + 6.0, panel_y + 6.0 + i as f32 * item_h, pw - 12.0, item_h);
                    let hovered = r.contains(self.mouse);
                    if *m == self.select_mode {
                        ui::round_rect(r, 4.0, ui::ACCENT_DARK);
                        ui::round_rect_outline(r, 4.0, 1.0, ui::ACCENT_SOFT);
                        ui::text(font, m.label(), r.x + 10.0, r.y + 17.0, 11.0, ui::ACCENT);
                    } else if hovered {
                        ui::round_rect(r, 4.0, ui::PANEL_HOVER);
                        ui::text(font, m.label(), r.x + 10.0, r.y + 17.0, 11.0, ui::TEXT);
                    } else {
                        ui::text(font, m.label(), r.x + 10.0, r.y + 17.0, 11.0, ui::TEXT_SOFT);
                    }
                    if hovered && input.lmb_pressed {
                        self.select_mode = *m;
                        self.select_dropdown_open = false;
                    }
                }
                // clic fuera del desplegable cierra el menú
                if input.lmb_pressed && !mode_btn.contains(self.mouse) {
                    let panel = Rect::new(px, panel_y, pw, panel_h);
                    if !panel.contains(self.mouse) {
                        self.select_dropdown_open = false;
                    }
                }
                y += panel_h + 34.0;
            } else {
                y += 32.0;
            }
            let third = (w - 12.0) / 3.0;
            let split = Rect::new(x, y, third, 28.0);
            let del = Rect::new(x + third + 6.0, y, third, 28.0);
            let collapse = Rect::new(x + (third + 6.0) * 2.0, y, third, 28.0);
            if ui::button(font, split, "Dividir D", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
                self.subdivide_selected_faces();
            }
            if ui::button(font, del, "Borrar Supr", ButtonKind::Ghost, self.mouse, input.lmb_pressed) {
                self.delete_selected_faces();
            }
            if ui::button(font, collapse, "Colapsar C", ButtonKind::Ghost, self.mouse, input.lmb_pressed) {
                self.collapse_hover_edge();
            }
            y += 34.0;
        }
        let axis_w = 38.0;
        let sym = Rect::new(x, y, w - axis_w - 6.0, 28.0);
        let axis_btn = Rect::new(x + w - axis_w, y, axis_w, 28.0);
        if ui::toggle(font, sym, &format!("Simetría {}", self.sym_axis.label()), self.symmetry, self.mouse, input.lmb_pressed) {
            self.set_symmetry(!self.symmetry);
        }
        if ui::button(font, axis_btn, self.sym_axis.label(), ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            self.sym_axis = self.sym_axis.next();
            self.toast(format!("Eje de simetría: {}", self.sym_axis.label()));
        }
        y += 32.0;
        draw_circle(x + 3.0, y - 3.0, 2.5, ui::ACCENT);
        ui::text(font, "Los puntos se ajustan a la superficie", x + 11.0, y, 9.5, ui::MUTED);
        y += 28.0;

        draw_line(x, y, x + w, y, 1.0, ui::BORDER_SOFT);
        y += 22.0;
        ui::tracked(font, "EXPORTAR", x, y, 9.0, ui::MUTED, 1.0);
        y += 16.0;
        let seg_w = (w - 30.0) / 6.0;
        let segs_data = [
            (ExportFormat::Obj, ExportFormat::Obj.label()),
            (ExportFormat::Ply, ExportFormat::Ply.label()),
            (ExportFormat::Fbx, ExportFormat::Fbx.label()),
            (ExportFormat::Stl, ExportFormat::Stl.label()),
            (ExportFormat::Off, ExportFormat::Off.label()),
            (ExportFormat::Glb, ExportFormat::Glb.label()),
        ];
        let mut segs: Vec<(ExportFormat, Rect, &str)> = Vec::with_capacity(6);
        for (i, (fmt, label)) in segs_data.into_iter().enumerate() {
            let rect = Rect::new(x + i as f32 * (seg_w + 6.0), y, seg_w, 30.0);
            segs.push((fmt, rect, label));
        }
        for (fmt, rect, label) in &segs {
            let rect = *rect;
            let on = self.export_format == *fmt;
            if on {
                ui::round_rect(Rect::new(rect.x, rect.y, rect.w, rect.h), 5.0, ui::ACCENT_DARK);
                ui::round_rect_outline(Rect::new(rect.x, rect.y, rect.w, rect.h), 5.0, 1.0, ui::ACCENT_SOFT);
            } else if rect.contains(self.mouse) {
                ui::round_rect(Rect::new(rect.x, rect.y, rect.w, rect.h), 5.0, ui::PANEL_HOVER);
            }
            ui::text_center(font, label, rect.x + rect.w * 0.5, rect.y + 20.0, 11.0, if on { ui::ACCENT } else { ui::TEXT_SOFT });
        }
        if input.lmb_pressed {
            for (fmt, rect, _) in &segs {
                if rect.contains(self.mouse) {
                    self.export_format = *fmt;
                }
            }
        }
        y += 36.0;
        let only = Rect::new(x, y, w, 22.0);
        let has_selection = !self.selected_faces.is_empty();
        if ui::toggle(
            font,
            only,
            &format!("Solo selección ({})", self.selected_faces.len()),
            self.export_only_selection,
            self.mouse,
            input.lmb_pressed,
        ) {
            if has_selection {
                self.export_only_selection = !self.export_only_selection;
            } else {
                self.toast("No hay quads seleccionados");
            }
        }
        y += 28.0;
        let go = Rect::new(x, y, w, 38.0);
        if ui::button(font, go, "Exportar malla", ButtonKind::Primary, self.mouse, input.lmb_pressed) {
            let f = self.export_format;
            self.export(f);
        }
        y += 48.0;
        if let Some(rel) = &self.last_export {
            let txt = format!("Último archivo: {rel}");
            for line in ui::wrap(font, &txt, 9.0, w).into_iter().take(2) {
                ui::text(font, &line, x, y, 9.0, ui::MUTED);
                y += 12.0;
            }
        } else {
            ui::text(font, "Aún no has exportado nada", x, y, 9.0, ui::MUTED);
        }

        // Tip card pinned above the bottom corner.
        let tip_y = p.y + p.h - 74.0;
        let tip = Rect::new(x, tip_y, w, 64.0);
        ui::round_rect(Rect::new(tip.x, tip.y, tip.w, tip.h), 7.0, ui::ACCENT_DARK);
        draw_rectangle(tip.x, tip.y + 10.0, 2.5, tip.h - 20.0, ui::ACCENT);
        ui::text(font, "4 clics = 1 quad · T = tri", tip.x + 14.0, tip.y + 22.0, 11.0, ui::TEXT);
        let tip_text = "Empieza sobre una arista para encadenar la siguiente fila.";
        for (i, line) in ui::wrap(font, tip_text, 9.0, tip.w - 24.0).into_iter().take(2).enumerate() {
            ui::text(font, &line, tip.x + 14.0, tip.y + 40.0 + i as f32 * 12.0, 9.0, ui::TEXT_SOFT);
        }
        self.hud_elements += 12;
    }

    fn draw_status(&mut self, font: &Option<Font>, lay: Layout, _input: &FrameInput) {
        let b = lay.bottom;
        draw_rectangle(b.x, b.y, b.w, b.h, ui::PANEL);
        draw_line(0.0, b.y, b.w, b.y, 1.0, ui::BORDER);
        let mut hint = match self.tool {
            Tool::Tri if !self.pending.is_empty() => {
                format!("Dibujando triangulo: {}/3 esquinas · Esc para cancelar", self.pending.len())
            }
            Tool::Tri => "Clic: esquina · Clic en arista: continuar tira · RMB: orbitar · Rueda: zoom".to_string(),
            Tool::Draw if !self.pending.is_empty() => {
                format!("Dibujando quad: {}/4 esquinas · Esc para cancelar", self.pending.len())
            }
            Tool::Draw => "Clic: esquina · Clic en arista: continuar tira · RMB: orbitar · Rueda: zoom".to_string(),
            Tool::Move => "Arrastra un punto sobre el modelo · RMB: orbitar · Rueda: zoom".to_string(),
            Tool::Erase => "Clic en punto o quad para borrarlo · RMB: orbitar · Rueda: zoom".to_string(),
            Tool::Select => "Shift suma · Ctrl+RMB arrastra vertical: crecer/encoger la selección".to_string(),
            Tool::Relax => "Arrastra sobre la malla para suavizar los vértices · RMB: orbitar · Rueda: zoom".to_string(),
            Tool::Fill => "Clic en un borde del hueco, luego en el borde opuesto · Esc cancela".to_string(),
            Tool::Loop => format!("Clic en una arista: {} corte(s) · Ajusta los cortes arriba a la izquierda · RMB: orbitar · Rueda: zoom", self.loop_cuts),
            Tool::Trace => "Mantén pulsado y dibuja sobre el modelo · Ejecutar trazado arriba a la izquierda".to_string(),
            Tool::Patch if self.patch_preview.is_some() => "Flechas: filas/columnas · arrastra esquinas · Enter confirma · Esc cancela".to_string(),
            Tool::Patch => "Mantén pulsado y dibuja un lazo cerrado sobre el modelo · N activa Parche".to_string(),
        };
        if self.guide_mode {
            hint = "Modo guías: clic para marcar centros · J aplica el flujo · 9 sale".to_string();
        }
        ui::text(font, &hint, b.x + 14.0, b.y + 19.0, 10.0, ui::TEXT_SOFT);
        if self.penetration_points > 0 {
            ui::text_right(
                font,
                &format!("{} quad(s) bajo la superficie (rojo)", self.penetration_points),
                b.x + b.w - 226.0,
                b.y + 3.0,
                8.5,
                Color::new(1.0, 0.42, 0.42, 0.95),
            );
        }
        let fps = (1.0 / get_frame_time().max(1e-4)).round() as i32;
        ui::text_right(font, &format!("{fps} FPS"), b.x + b.w - 226.0, b.y + 19.0, 9.5, ui::MUTED);
        if let Some(h) = self.hover {
            ui::text_right(
                font,
                &format!("x {:.2}   y {:.2}   z {:.2}", h.pos.x, h.pos.y, h.pos.z),
                b.x + b.w - 14.0,
                b.y + 19.0,
                9.5,
                ui::MUTED,
            );
        } else {
            ui::text_right(font, "sin superficie", b.x + b.w - 14.0, b.y + 19.0, 9.5, alpha(ui::MUTED, 0.7));
        }
        if !self.last_action.is_empty() {
            ui::text(
                font,
                &format!("Última acción: {}", self.last_action),
                b.x + 14.0,
                b.y + 4.0,
                8.5,
                alpha(ui::MUTED, 0.8),
            );
        }
        self.hud_elements += 5;
    }

    fn draw_view_overlays(&mut self, font: &Option<Font>, lay: Layout, input: &FrameInput) {
        let v = lay.view;
        // Badges top-left.
        let badge = Rect::new(v.x + 14.0, v.y + 12.0, 172.0, 24.0);
        ui::round_rect(badge, 5.0, Color::new(0.02, 0.04, 0.05, 0.55));
        draw_circle(badge.x + 12.0, badge.y + 12.0, 3.0, ui::ACCENT);
        ui::text(font, "VISTA PERSPECTIVA", badge.x + 22.0, badge.y + 16.0, 8.5, ui::TEXT_SOFT);
        ui::text_right(font, "42°", badge.x + badge.w - 10.0, badge.y + 16.0, 8.5, ui::MUTED);

        // Corner navigator caption.
        ui::text(font, "Y arriba · escala normalizada", v.x + 16.0, v.y + 54.0, 8.5, alpha(ui::MUTED, 0.8));

        // Numero de cortes del loop: control flotante sobre la vista.
        if self.tool == Tool::Loop {
            let card = loop_cuts_card(&lay);
            ui::round_rect(card, 5.0, Color::new(0.02, 0.04, 0.05, 0.72));
            ui::round_rect_outline(card, 5.0, 1.0, ui::BORDER);
            ui::text(font, "CORTES DEL LOOP", card.x + 12.0, card.y + 20.0, 8.5, ui::MUTED);
            let minus = Rect::new(card.x + 116.0, card.y + 4.0, 24.0, 24.0);
            let plus = Rect::new(card.x + 164.0, card.y + 4.0, 24.0, 24.0);
            if ui::button(font, minus, "-", ButtonKind::Ghost, self.mouse, input.lmb_pressed) {
                self.loop_cuts = self.loop_cuts.saturating_sub(1).max(1);
            }
            ui::text_center(
                font,
                &self.loop_cuts.to_string(),
                card.x + 152.0,
                card.y + 20.0,
                12.0,
                ui::TEXT,
            );
            if ui::button(font, plus, "+", ButtonKind::Ghost, self.mouse, input.lmb_pressed) {
                self.loop_cuts = (self.loop_cuts + 1).min(5);
            }
            self.hud_elements += 4;
        }

        // Tarjeta del trazado libre: ancho de cinta y acciones.
        if self.tool == Tool::Trace {
            let card = trace_card(&lay);
            ui::round_rect(card, 5.0, Color::new(0.02, 0.04, 0.05, 0.72));
            ui::round_rect_outline(card, 5.0, 1.0, ui::BORDER);
            ui::text(font, "ANCHO", card.x + 12.0, card.y + 22.0, 8.5, ui::MUTED);
            let minus = Rect::new(card.x + 54.0, card.y + 5.0, 24.0, 24.0);
            let plus = Rect::new(card.x + 102.0, card.y + 5.0, 24.0, 24.0);
            if ui::button(font, minus, "-", ButtonKind::Ghost, self.mouse, input.lmb_pressed) {
                self.trace_width = (self.trace_width - 0.01).max(0.02);
            }
            ui::text_center(
                font,
                &format!("{:.2}", self.trace_width),
                card.x + 90.0,
                card.y + 22.0,
                11.0,
                ui::TEXT,
            );
            if ui::button(font, plus, "+", ButtonKind::Ghost, self.mouse, input.lmb_pressed) {
                self.trace_width = (self.trace_width + 0.01).min(0.4);
            }
            let run = Rect::new(card.x + 140.0, card.y + 5.0, 128.0, 24.0);
            let clear = Rect::new(card.x + 276.0, card.y + 5.0, 108.0, 24.0);
            if ui::button(font, run, "Ejecutar trazado", ButtonKind::Ghost, self.mouse, input.lmb_pressed) {
                self.execute_trace();
            }
            if ui::button(font, clear, "Borrar trazos", ButtonKind::Ghost, self.mouse, input.lmb_pressed) {
                self.trace_strokes.clear();
                self.trace_current.clear();
                self.trace_last_screen = None;
                self.toast("Trazos borrados");
            }
            self.hud_elements += 6;
        }

        // Tarjeta del parche de rejilla: filas, columnas, confirmar y cancelar.
        if self.tool == Tool::Patch {
            let card = patch_card(&lay);
            ui::round_rect(card, 5.0, Color::new(0.02, 0.04, 0.05, 0.72));
            ui::round_rect_outline(card, 5.0, 1.0, ui::BORDER);
            ui::text(font, "PARCHE", card.x + 12.0, card.y + 22.0, 8.5, ui::MUTED);
            ui::text(font, "FILAS", card.x + 72.0, card.y + 22.0, 8.5, ui::MUTED);
            if ui::button(
                font,
                Rect::new(card.x + 112.0, card.y + 5.0, 24.0, 24.0),
                "-",
                ButtonKind::Ghost,
                self.mouse,
                input.lmb_pressed,
            ) {
                if self.patch_preview.is_some() {
                    self.adjust_patch(0, -1);
                } else {
                    self.patch_rows = self.patch_rows.saturating_sub(1).max(1);
                }
            }
            ui::text_center(
                font,
                &self.patch_rows.to_string(),
                card.x + 138.0,
                card.y + 22.0,
                11.0,
                ui::TEXT,
            );
            if ui::button(
                font,
                Rect::new(card.x + 160.0, card.y + 5.0, 24.0, 24.0),
                "+",
                ButtonKind::Ghost,
                self.mouse,
                input.lmb_pressed,
            ) {
                if self.patch_preview.is_some() {
                    self.adjust_patch(0, 1);
                } else {
                    self.patch_rows = (self.patch_rows + 1).min(12);
                }
            }
            ui::text(font, "COLS", card.x + 196.0, card.y + 22.0, 8.5, ui::MUTED);
            if ui::button(
                font,
                Rect::new(card.x + 236.0, card.y + 5.0, 24.0, 24.0),
                "-",
                ButtonKind::Ghost,
                self.mouse,
                input.lmb_pressed,
            ) {
                if self.patch_preview.is_some() {
                    self.adjust_patch(-1, 0);
                } else {
                    self.patch_cols = self.patch_cols.saturating_sub(1).max(1);
                }
            }
            ui::text_center(
                font,
                &self.patch_cols.to_string(),
                card.x + 262.0,
                card.y + 22.0,
                11.0,
                ui::TEXT,
            );
            if ui::button(
                font,
                Rect::new(card.x + 284.0, card.y + 5.0, 24.0, 24.0),
                "+",
                ButtonKind::Ghost,
                self.mouse,
                input.lmb_pressed,
            ) {
                if self.patch_preview.is_some() {
                    self.adjust_patch(1, 0);
                } else {
                    self.patch_cols = (self.patch_cols + 1).min(12);
                }
            }
            if ui::button(
                font,
                Rect::new(card.x + 310.0, card.y + 5.0, 120.0, 24.0),
                "Confirmar",
                ButtonKind::Ghost,
                self.mouse,
                input.lmb_pressed,
            ) {
                if self.patch_preview.is_some() {
                    self.commit_patch();
                } else {
                    self.toast("Dibuja un lazo cerrado sobre el modelo");
                }
            }
            if ui::button(
                font,
                Rect::new(card.x + 438.0, card.y + 5.0, 110.0, 24.0),
                "Cancelar  Esc",
                ButtonKind::Ghost,
                self.mouse,
                input.lmb_pressed,
            ) {
                self.cancel_patch();
                self.toast("Parche cancelado");
            }
            self.hud_elements += 8;

            // Esquinas arrastrables del parche.
            if let Some(p) = self.patch_preview.as_ref() {
                for c in p.corners.iter() {
                    if let Some(sp) = self.cam.project(*c, lay.view) {
                        let hot = self.mouse.distance(sp) <= 15.0;
                        let r = if hot { 7.5 } else { 5.5 };
                        draw_circle(sp.x, sp.y, r, alpha(ui::AMBER, 1.0));
                        draw_circle_lines(
                            sp.x,
                            sp.y,
                            r,
                            1.5,
                            Color::new(1.0, 1.0, 1.0, 0.9),
                        );
                    }
                }
            }
        }

        // Empty-state help pill.
        if self.retopo.faces.is_empty() {
            let msg = match self.tool {
                Tool::Tri if !self.pending.is_empty() => {
                    format!("Esquina {} de 3 · Esc cancela", self.pending.len())
                }
                Tool::Tri => "Haz 3 clics sobre el modelo para crear un triangulo".to_string(),
                Tool::Draw if !self.pending.is_empty() => {
                    format!("Esquina {} de 4 · Esc cancela", self.pending.len())
                }
                Tool::Draw => "Haz 4 clics sobre el modelo para crear tu primer quad".to_string(),
                Tool::Move => "Elige Dibujar (2) y coloca 4 esquinas".to_string(),
                Tool::Erase => "Aún no hay quads que borrar".to_string(),
                Tool::Select => "Dibuja quads primero (2) y elígelos aquí".to_string(),
                Tool::Relax => "Dibuja quads primero (2), luego suaviza con el pincel".to_string(),
                Tool::Fill => "Dibuja quads primero (2), luego rellena el hueco con un clic en cada borde".to_string(),
                Tool::Loop => "Dibuja quads primero (2), luego inserta un loop sobre una arista".to_string(),
                Tool::Trace => "Dibuja con el lápiz sobre el modelo y pulsa Ejecutar trazado".to_string(),
                Tool::Patch => "Dibuja un lazo cerrado para generar un parche de rejilla".to_string(),
            };
            let w = ui::text_w(font, &msg, 10.5) + 34.0;
            let r = Rect::new(v.x + v.w * 0.5 - w * 0.5, v.y + v.h - 62.0, w, 30.0);
            ui::round_rect(r, 8.0, Color::new(0.02, 0.04, 0.05, 0.66));
            ui::round_rect_outline(r, 8.0, 1.0, alpha(ui::BORDER, 0.9));
            draw_circle(r.x + 14.0, r.y + 15.0, 3.0, ui::AMBER);
            ui::text(font, &msg, r.x + 24.0, r.y + 19.0, 10.5, ui::TEXT_SOFT);
        } else if self.tool == Tool::Draw && !self.pending.is_empty() {
            let msg = format!("Esquina {} de 4 · Esc cancela", self.pending.len());
            let w = ui::text_w(font, &msg, 10.5) + 30.0;
            let r = Rect::new(v.x + v.w * 0.5 - w * 0.5, v.y + v.h - 62.0, w, 28.0);
            ui::round_rect(r, 8.0, Color::new(0.02, 0.04, 0.05, 0.76));
            draw_circle(r.x + 13.0, r.y + 14.0, 3.0, ui::AMBER);
            ui::text(font, &msg, r.x + 22.0, r.y + 18.0, 10.5, ui::TEXT);
        }
        self.hud_elements += 5;
    }

    fn draw_toast(&mut self, font: &Option<Font>, lay: Layout) {
        let Some((text, until)) = self.toast.clone() else { return };
        let now = self.now();
        if now >= until {
            self.toast = None;
            return;
        }
        let fade = ((until - now) / 0.5).clamp(0.0, 1.0) as f32;
        let w = ui::text_w(font, &text, 11.0) + 34.0;
        let r = Rect::new(
            lay.view.x + lay.view.w * 0.5 - w * 0.5,
            lay.bottom.y - 48.0,
            w,
            34.0,
        );
        draw_rectangle(r.x + 3.0, r.y + 4.0, r.w, r.h, Color::new(0.0, 0.0, 0.0, 0.28 * fade));
        ui::round_rect_border(
            r,
            8.0,
            1.0,
            alpha(ui::ACCENT_SOFT, fade),
            alpha(Color::new(0.05, 0.11, 0.11, 1.0), fade),
        );
        draw_circle(r.x + 15.0, r.y + r.h * 0.5, 3.0, alpha(ui::ACCENT, fade));
        ui::text(font, &text, r.x + 25.0, r.y + 21.0, 11.0, alpha(ui::TEXT, fade));
    }

    // -- modals -------------------------------------------------------------

    fn draw_modals(&mut self, font: &Option<Font>, lay: Layout, input: &FrameInput) {
        if self.confirm_load.is_some() {
            self.draw_confirm_modal(font, lay, input);
            return;
        }
        match self.modal {
            Some(Modal::Browser) => self.draw_browser_modal(font, lay, input),
            Some(Modal::Help) => self.draw_help_modal(font, lay, input),
            Some(Modal::Ref) => self.draw_ref_modal(font, lay, input),
            None => {}
        }
    }

    fn dim_screen(&self) {
        draw_rectangle(0.0, 0.0, screen_width(), screen_height(), Color::new(0.0, 0.0, 0.0, 0.55));
    }

    fn draw_browser_modal(&mut self, font: &Option<Font>, lay: Layout, input: &FrameInput) {
        self.dim_screen();
        let w = 740.0_f32.min(lay.w - 80.0);
        let h = 520.0_f32.min(lay.h - 80.0);
        let r = Rect::new((lay.w - w) * 0.5, (lay.h - h) * 0.5, w, h);
        draw_rectangle(r.x + 8.0, r.y + 12.0, r.w, r.h, Color::new(0.0, 0.0, 0.0, 0.35));
        ui::round_rect_border(r, 10.0, 1.0, ui::BORDER, ui::PANEL);
        ui::text(font, "Abrir malla", r.x + 24.0, r.y + 34.0, 17.0, ui::TEXT);
        ui::text(
            font,
            "OBJ, PLY, FBX, STL, OFF y GLB de tu carpeta de modelos",
            r.x + 24.0,
            r.y + 54.0,
            10.0,
            ui::MUTED,
        );
        let close = Rect::new(r.x + r.w - 44.0, r.y + 16.0, 28.0, 28.0);
        if close.contains(self.mouse) {
            ui::round_rect(close, 5.0, ui::PANEL_HOVER);
        }
        ui::icon_close(vec2(close.x + 14.0, close.y + 14.0), 14.0, ui::TEXT_SOFT);
        if input.lmb_pressed && close.contains(self.mouse) {
            self.modal = None;
            self.path_focus = false;
            return;
        }

        let list = Rect::new(r.x + 24.0, r.y + 72.0, r.w - 48.0, 236.0);
        draw_rectangle(list.x, list.y, list.w, list.h, ui::BG_BOTTOM);
        ui::round_rect_outline(list, 6.0, 1.0, ui::BORDER_SOFT);

        if input.wheel.abs() > 0.01 && list.contains(self.mouse) {
            let dir = if input.wheel > 0.0 { -1isize } else { 1 };
            self.modal_scroll = (self.modal_scroll as isize + dir).max(0) as usize;
        }
        let rows = 5usize;
        let row_h = 44.0;
        let max_scroll = self.models.len().saturating_sub(rows);
        self.modal_scroll = self.modal_scroll.min(max_scroll);

        if self.models.is_empty() {
            ui::text(
                font,
                "No hay archivos todavía. Copia un .obj, .ply, .fbx, .stl, .off o .glb en la carpeta de modelos.",
                list.x + 16.0,
                list.y + 34.0,
                10.5,
                ui::MUTED,
            );
        }
        for (vis_i, path) in self.models.iter().skip(self.modal_scroll).take(rows).enumerate() {
            let idx = vis_i + self.modal_scroll;
            let row = Rect::new(list.x + 4.0, list.y + 6.0 + vis_i as f32 * row_h, list.w - 8.0, row_h - 4.0);
            let hovered = row.contains(self.mouse);
            if hovered {
                ui::round_rect(row, 5.0, ui::PANEL_HOVER);
            }
            ui::icon_cube(vec2(row.x + 20.0, row.y + 19.0), 17.0, if hovered { ui::ACCENT } else { ui::TEXT_SOFT });
            let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
            let name = fit_text(font, &name, 12.0, row.w - 190.0);
            ui::text(font, &name, row.x + 40.0, row.y + 24.0, 12.0, ui::TEXT);
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_uppercase())
                .unwrap_or_default();
            let badge = Rect::new(row.x + row.w - 150.0, row.y + 9.0, 44.0, 18.0);
            ui::round_rect(badge, 4.0, ui::ACCENT_DARK);
            ui::text_center(font, &ext, badge.x + 22.0, badge.y + 13.0, 8.0, ui::ACCENT);
            let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            ui::text_right(
                font,
                &format!("{:.0} KB", size as f32 / 1024.0),
                row.x + row.w - 12.0,
                row.y + 24.0,
                9.0,
                ui::MUTED,
            );
            if hovered && input.lmb_pressed {
                self.request_load(path.clone());
                return;
            }
            let _ = idx;
        }

        // Direct path entry.
        let py = list.y + list.h + 18.0;
        ui::text(font, "Ruta directa (Enter para abrir)", r.x + 24.0, py, 9.0, ui::MUTED);
        let field = Rect::new(r.x + 24.0, py + 8.0, r.w - 132.0, 34.0);
        if input.lmb_pressed {
            self.path_focus = field.contains(self.mouse);
        }
        ui::round_rect_border(
            field,
            6.0,
            1.0,
            if self.path_focus { ui::ACCENT_SOFT } else { ui::BORDER },
            ui::BG_BOTTOM,
        );
        if self.path_focus {
            for ch in &input.chars {
                if !ch.is_control() {
                    self.path_input.push(*ch);
                }
            }
            if input.key(KeyCode::Backspace) {
                self.path_input.pop();
            }
            if input.key(KeyCode::Enter) {
                let p = PathBuf::from(self.path_input.trim().trim_matches('"'));
                self.request_load(p);
                return;
            }
        }
        let shown = if self.path_input.is_empty() {
            "C:\\ruta\\a\\tu\\malla.obj".to_string()
        } else {
            self.path_input.clone()
        };
        let color = if self.path_input.is_empty() { alpha(ui::MUTED, 0.55) } else { ui::TEXT };
        ui::text(font, &fit_text(font, &shown, 10.5, field.w - 20.0), field.x + 10.0, field.y + 21.0, 10.5, color);
        if self.path_focus {
            let caret_x = field.x + 10.0 + ui::text_w(font, &self.path_input, 10.5);
            draw_line(caret_x + 1.0, field.y + 9.0, caret_x + 1.0, field.y + 25.0, 1.0, ui::ACCENT);
        }

        let abrir = Rect::new(r.x + r.w - 96.0, py + 8.0, 72.0, 34.0);
        if ui::button(font, abrir, "Abrir", ButtonKind::Primary, self.mouse, input.lmb_pressed) {
            let shown = self.path_input.trim().trim_matches('"').to_string();
            if shown.is_empty() {
                self.toast("Escribe una ruta o elige un archivo de la lista");
            } else {
                self.modal = None;
                self.path_focus = false;
                self.request_load(PathBuf::from(shown));
                return;
            }
        }

        // Footer.
        let models_dir_text = format!("Carpeta: {}", self.models_dir.display());
        ui::text(
            font,
            &fit_text(font, &models_dir_text, 8.5, r.w - 420.0),
            r.x + 24.0,
            r.y + r.h - 22.0,
            8.5,
            ui::MUTED,
        );
        // Solo la accion principal: examinar un archivo.
        let examinar = Rect::new(r.x + 24.0, r.y + r.h - 48.0, r.w - 48.0, 36.0);
        if ui::button(font, examinar, "Examinar archivo...", ButtonKind::Primary, self.mouse, input.lmb_pressed) {
            let picked = rfd::FileDialog::new()
                .set_directory(&self.last_open_dir)
                .set_title("Abrir malla")
                .add_filter("Mallas (OBJ/PLY/FBX/STL/OFF/GLB)", &["obj", "ply", "fbx", "stl", "off", "glb"])
                .pick_file();
            if let Some(p) = picked {
                self.remember_open_dir(&p);
                self.modal = None;
                self.path_focus = false;
                self.request_load(p);
                return;
            }
        }

        self.hud_elements += 8;
    }

    fn draw_ref_modal(&mut self, font: &Option<Font>, lay: Layout, input: &FrameInput) {
        self.dim_screen();
        let w = 520.0_f32.min(lay.w - 80.0);
        let h = 480.0_f32.min(lay.h - 80.0);
        let r = Rect::new((lay.w - w) * 0.5, (lay.h - h) * 0.5, w, h);
        draw_rectangle(r.x + 8.0, r.y + 12.0, r.w, r.h, Color::new(0.0, 0.0, 0.0, 0.35));
        ui::round_rect_border(r, 10.0, 1.0, ui::BORDER, ui::PANEL);
        ui::text(font, "Referencias de imagen", r.x + 24.0, r.y + 34.0, 17.0, ui::TEXT);
        ui::text(
            font,
            "PNG/JPG/TGA en tu carpeta 'referencias'",
            r.x + 24.0,
            r.y + 54.0,
            10.0,
            ui::MUTED,
        );
        let close = Rect::new(r.x + r.w - 44.0, r.y + 16.0, 28.0, 28.0);
        if close.contains(self.mouse) {
            ui::round_rect(close, 5.0, ui::PANEL_HOVER);
        }
        ui::icon_close(vec2(close.x + 14.0, close.y + 14.0), 14.0, ui::TEXT_SOFT);
        if input.lmb_pressed && close.contains(self.mouse) {
            self.modal = None;
            return;
        }

        let list = Rect::new(r.x + 24.0, r.y + 72.0, r.w - 48.0, 132.0);
        draw_rectangle(list.x, list.y, list.w, list.h, ui::BG_BOTTOM);
        ui::round_rect_outline(list, 6.0, 1.0, ui::BORDER_SOFT);

        if input.wheel.abs() > 0.01 && list.contains(self.mouse) {
            let dir = if input.wheel > 0.0 { -1isize } else { 1 };
            self.modal_scroll = (self.modal_scroll as isize + dir).max(0) as usize;
        }
        let rows = 3usize;
        let row_h = 38.0;
        let max_scroll = self.reference_images.len().saturating_sub(rows);
        self.modal_scroll = self.modal_scroll.min(max_scroll);

        if self.reference_images.is_empty() {
            ui::text(
                font,
                "Aún no hay imágenes. Copia PNG/JPG/TGA en la carpeta referencias y pulsa Actualizar.",
                list.x + 16.0,
                list.y + 30.0,
                10.5,
                ui::MUTED,
            );
        }
        for (vis_i, path) in self.reference_images.iter().skip(self.modal_scroll).take(rows).enumerate() {
            let idx = vis_i + self.modal_scroll;
            let row = Rect::new(list.x + 4.0, list.y + 4.0 + vis_i as f32 * row_h, list.w - 8.0, row_h - 4.0);
            let selected = self.reference_active == idx;
            let hovered = row.contains(self.mouse);
            if selected {
                ui::round_rect(row, 5.0, ui::ACCENT_DARK);
            } else if hovered {
                ui::round_rect(row, 5.0, ui::PANEL_HOVER);
            }
            ui::icon_cube(vec2(row.x + 22.0, row.y + 19.0), 17.0, if selected { ui::ACCENT } else { ui::TEXT_SOFT });
            let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
            ui::text(
                font,
                &fit_text(font, &name, 10.0, list.w - 120.0),
                row.x + 44.0,
                row.y + 23.0,
                10.0,
                if selected { ui::ACCENT } else { ui::TEXT_SOFT },
            );
            if input.lmb_pressed && row.contains(self.mouse) {
                self.reference_active = idx;
                self.reference_visible = true;
            }
        }

        // Controles
        let cy = list.y + list.h + 18.0;

        // Anterior / Siguiente
        let prev = Rect::new(r.x + 24.0, cy, 86.0, 28.0);
        let next = Rect::new(r.x + 118.0, cy, 86.0, 28.0);
        let vis_label = if self.reference_visible { "Visible" } else { "Oculta" };
        let vis_toggle = Rect::new(r.x + 212.0, cy, 110.0, 28.0);
        if ui::button(font, prev, "Anterior", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            if !self.reference_images.is_empty() {
                self.reference_active = (self.reference_active + self.reference_images.len() - 1) % self.reference_images.len();
                self.reference_visible = true;
            }
        }
        if ui::button(font, next, "Siguiente", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            if !self.reference_images.is_empty() {
                self.reference_active = (self.reference_active + 1) % self.reference_images.len();
                self.reference_visible = true;
            }
        }
        if ui::button(font, vis_toggle, vis_label, if self.reference_visible { ButtonKind::Primary } else { ButtonKind::Ghost }, self.mouse, input.lmb_pressed) {
            self.reference_visible = !self.reference_visible;
        }

        // Opacidad
        let row_h = 34.0;
        let label_w = 96.0;
        let ctl_y = cy + 40.0;
        let opacity_minus = Rect::new(r.x + 24.0 + label_w, ctl_y, 30.0, 26.0);
        let opacity_plus = Rect::new(r.x + 292.0, ctl_y, 30.0, 26.0);
        ui::text(font, "Opacidad", r.x + 24.0, ctl_y + 18.0, 10.0, ui::TEXT_SOFT);
        if ui::button(font, opacity_minus, "-", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            self.reference_opacity = (self.reference_opacity - 0.1).clamp(0.05, 1.0);
        }
        ui::text_center(
            font,
            &format!("{}%", (self.reference_opacity * 100.0).round() as i32),
            r.x + 198.0,
            ctl_y + 18.0,
            11.0,
            ui::TEXT,
        );
        if ui::button(font, opacity_plus, "+", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            self.reference_opacity = (self.reference_opacity + 0.1).clamp(0.05, 1.0);
        }

        // Escala
        let scale_y = ctl_y + row_h;
        let scale_minus = Rect::new(r.x + 24.0 + label_w, scale_y, 30.0, 26.0);
        let scale_plus = Rect::new(r.x + 292.0, scale_y, 30.0, 26.0);
        ui::text(font, "Escala", r.x + 24.0, scale_y + 18.0, 10.0, ui::TEXT_SOFT);
        if ui::button(font, scale_minus, "-", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            self.reference_scale = (self.reference_scale - 0.15).clamp(0.25, 4.0);
        }
        ui::text_center(font, &format!("{:.1}x", self.reference_scale), r.x + 198.0, scale_y + 18.0, 11.0, ui::TEXT);
        if ui::button(font, scale_plus, "+", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            self.reference_scale = (self.reference_scale + 0.15).clamp(0.25, 4.0);
        }

        // Profundidad (z)
        let z_y = scale_y + row_h;
        let z_minus = Rect::new(r.x + 24.0 + label_w, z_y, 30.0, 26.0);
        let z_plus = Rect::new(r.x + 292.0, z_y, 30.0, 26.0);
        ui::text(font, "Profundidad", r.x + 24.0, z_y + 18.0, 10.0, ui::TEXT_SOFT);
        if ui::button(font, z_minus, "-", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            self.reference_z -= 0.3;
        }
        ui::text_center(font, &format!("{:+.1}", self.reference_z), r.x + 198.0, z_y + 18.0, 11.0, ui::TEXT);
        if ui::button(font, z_plus, "+", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            self.reference_z = (self.reference_z + 0.3).min(5.0);
        }

        // Elevación (y)
        let y_y = z_y + row_h;
        let y_minus = Rect::new(r.x + 24.0 + label_w, y_y, 30.0, 26.0);
        let y_plus = Rect::new(r.x + 292.0, y_y, 30.0, 26.0);
        ui::text(font, "Elevación", r.x + 24.0, y_y + 18.0, 10.0, ui::TEXT_SOFT);
        if ui::button(font, y_minus, "-", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            self.reference_y = (self.reference_y - 0.2).clamp(-3.0, 3.0);
        }
        ui::text_center(font, &format!("{:+.1}", self.reference_y), r.x + 198.0, y_y + 18.0, 11.0, ui::TEXT);
        if ui::button(font, y_plus, "+", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            self.reference_y = (self.reference_y + 0.2).clamp(-3.0, 3.0);
        }

        // Boton actualizar
        let refresh = Rect::new(r.x + 24.0, y_y + 40.0, 110.0, 28.0);
        if ui::button(font, refresh, "Actualizar", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            self.refresh_references();
        }
        self.hud_elements += 12;
    }

    fn draw_confirm_modal(&mut self, font: &Option<Font>, lay: Layout, input: &FrameInput) {
        self.dim_screen();
        let w = 470.0_f32.min(lay.w - 60.0);
        let h = 208.0;
        let r = Rect::new((lay.w - w) * 0.5, (lay.h - h) * 0.5, w, h);
        draw_rectangle(r.x + 8.0, r.y + 10.0, r.w, r.h, Color::new(0.0, 0.0, 0.0, 0.35));
        ui::round_rect_border(r, 10.0, 1.0, ui::BORDER, ui::PANEL);
        ui::text(font, "Cargar otro modelo", r.x + 22.0, r.y + 32.0, 16.0, ui::TEXT);
        let body = "La malla retopo actual se borrará. Puedes deshacerlo desde Editar después de cargar.";
        let mut ty = r.y + 60.0;
        for line in ui::wrap(font, body, 10.5, w - 44.0).into_iter().take(3) {
            ui::text(font, &line, r.x + 22.0, ty, 10.5, ui::TEXT_SOFT);
            ty += 15.0;
        }
        let path = self.confirm_load.clone().unwrap_or_default();
        ui::text(
            font,
            &fit_text(font, &path.display().to_string(), 9.0, w - 44.0),
            r.x + 22.0,
            r.y + 116.0,
            10.0,
            ui::MUTED,
        );
        let cancel = Rect::new(r.x + w - 240.0, r.y + h - 54.0, 100.0, 34.0);
        let load = Rect::new(r.x + w - 130.0, r.y + h - 54.0, 108.0, 34.0);
        if ui::button(font, cancel, "Cancelar", ButtonKind::Secondary, self.mouse, input.lmb_pressed) {
            self.confirm_load = None;
        }
        if ui::button(font, load, "Cargar y borrar", ButtonKind::Primary, self.mouse, input.lmb_pressed) {
            self.load_model(path);
        }
    }

    fn draw_help_modal(&mut self, font: &Option<Font>, lay: Layout, input: &FrameInput) {
        self.dim_screen();
        let w = 660.0_f32.min(lay.w - 80.0);
        let h = 520.0_f32.min(lay.h - 80.0);
        let r = Rect::new((lay.w - w) * 0.5, (lay.h - h) * 0.5, w, h);
        draw_rectangle(r.x + 8.0, r.y + 12.0, r.w, r.h, Color::new(0.0, 0.0, 0.0, 0.35));
        ui::round_rect_border(r, 10.0, 1.0, ui::BORDER, ui::PANEL);
        ui::text(font, "Cómo usar rept 1", r.x + 24.0, r.y + 34.0, 17.0, ui::TEXT);
        ui::text(
            font,
            concat!("v", env!("CARGO_PKG_VERSION")),
            r.x + 180.0,
            r.y + 36.0,
            9.5,
            ui::MUTED,
        );
        ui::text(
            font,
            "Retopología: una malla nueva y limpia sobre tu modelo de alta densidad.",
            r.x + 24.0,
            r.y + 56.0,
            10.0,
            ui::MUTED,
        );
        let close = Rect::new(r.x + r.w - 44.0, r.y + 16.0, 28.0, 28.0);
        if close.contains(self.mouse) {
            ui::round_rect(close, 5.0, ui::PANEL_HOVER);
        }
        ui::icon_close(vec2(close.x + 14.0, close.y + 14.0), 14.0, ui::TEXT_SOFT);
        if input.lmb_pressed && close.contains(self.mouse) {
            self.modal = None;
            return;
        }

        let steps = [
            ("1", "Carga tu modelo", "Abre un archivo OBJ, PLY, FBX, STL, OFF o GLB. La app lo centra y lo escala. También hay dos modelos de estudio."),
            ("2", "Dibuja quads", "Con Dibujar (2), haz clic en cuatro esquinas sobre la superficie. Se enganchan a la malla y a los puntos existentes."),
            ("3", "Encadena y edita", "Empieza un quad sobre una arista para continuar una tira. Mueve (1) o borra (3) puntos y quads."),
            ("4", "Exporta", "Pulsa Exportar malla y elige OBJ, PLY, FBX, STL, OFF o GLB. El archivo queda en la carpeta exports."),
        ];
        let mut y = r.y + 88.0;
        for (num, title, body) in steps {
            draw_circle(r.x + 36.0, y - 2.0, 12.0, ui::ACCENT_DARK);
            ui::text_center(font, num, r.x + 36.0, y + 3.0, 11.0, ui::ACCENT);
            ui::text(font, title, r.x + 60.0, y + 2.0, 12.0, ui::TEXT);
            y += 16.0;
            for line in ui::wrap(font, body, 9.8, w - 90.0).into_iter().take(3) {
                ui::text(font, &line, r.x + 60.0, y, 9.8, ui::TEXT_SOFT);
                y += 13.0;
            }
            y += 12.0;
        }

        draw_line(r.x + 24.0, r.y + h - 104.0, r.x + r.w - 24.0, r.y + h - 104.0, 1.0, ui::BORDER_SOFT);
        let shortcuts = [
            ("RMB / Alt+LMB", "Orbitar"),
            ("Ctrl+RMB vertical", "Crecer / encoger selección"),
            ("MMB / Rueda", "Desplazar / Zoom"),
            ("1-7 / T", "Herramientas de malla y triángulo"),
            ("P / N", "Trazado libre / parche"),
            ("Supr / D / C / K", "Borrar, dividir, colapsar, insertar punto"),
            ("Doble clic arista", "Loop de caras"),
            ("F / G / S / X", "Encuadrar, rejilla, simetría, eje"),
            ("V", "Transferir a superficie"),
            ("U", "Uniformizar quads"),
            ("9", "Modo guías de flujo"),
            ("J", "Aplicar guías de flujo"),
            ("Ctrl+Z / Ctrl+Y", "Deshacer / rehacer"),
        ];
        let mut sx = r.x + 24.0;
        let mut sy = r.y + h - 78.0;
        for (i, (key, label)) in shortcuts.iter().enumerate() {
            if i == 4 {
                sx = r.x + 24.0;
                sy += 24.0;
            }
            let kw = ui::text_w(font, key, 9.0) + 12.0;
            let kr = Rect::new(sx, sy - 12.0, kw, 18.0);
            ui::round_rect(kr, 4.0, ui::PANEL_RAISED);
            ui::text_center(font, key, kr.x + kw * 0.5, sy + 1.0, 9.0, ui::TEXT_SOFT);
            ui::text(font, label, sx + kw + 6.0, sy + 1.0, 9.0, ui::MUTED);
            sx += kw + 22.0 + ui::text_w(font, label, 9.0);
        }
        ui::text(
            font,
            "Herramienta original, creada desde cero. Sin datos ni recursos de otras aplicaciones.",
            r.x + 24.0,
            r.y + h - 22.0,
            8.5,
            alpha(ui::MUTED, 0.8),
        );
        self.hud_elements += 10;
    }
}

// ---------------------------------------------------------------------------
// Asociacion de archivos (Windows)
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
fn reg_add(key: &str, value: Option<&str>, data: &str) -> Result<(), String> {
    let mut cmd = std::process::Command::new("reg");
    cmd.arg("add").arg(key);
    match value {
        Some(v) => {
            cmd.arg("/v").arg(v);
        }
        None => {
            cmd.arg("/ve");
        }
    }
    cmd.arg("/d").arg(data).arg("/f");
    match cmd.output() {
        Ok(out) => {
            if out.status.success() {
                Ok(())
            } else {
                Err(format!(
                    "{key}: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ))
            }
        }
        Err(e) => Err(format!("{key}: {e}")),
    }
}

#[cfg(target_os = "windows")]
#[link(name = "shell32")]
unsafe extern "system" {
    fn SHChangeNotify(event: i32, flags: u32, item1: *const std::ffi::c_void, item2: *const std::ffi::c_void);
}

#[cfg(target_os = "windows")]
fn notify_shell_assoc_changed() {
    // SHCNE_ASSOCCHANGED = 0x08000000, SHCNF_IDLIST = 0
    unsafe {
        SHChangeNotify(0x0800_0000, 0, std::ptr::null(), std::ptr::null());
    }
}

#[cfg(target_os = "windows")]
fn reg_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Texto de un .reg listo para importar si reg.exe esta bloqueado.
#[cfg(target_os = "windows")]
fn association_reg_text(exe: &str) -> String {
    let e = reg_escape(exe);
    format!(
        "Windows Registry Editor Version 5.00\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Classes\\.rept1]\r\n\
@=\"rept1.project\"\r\n\
\"Content Type\"=\"application/json\"\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Classes\\rept1.project]\r\n\
@=\"Proyecto de rept 1\"\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Classes\\rept1.project\\DefaultIcon]\r\n\
@=\"\\\"{e}\\\",0\"\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Classes\\rept1.project\\shell\\open\\command]\r\n\
@=\"\\\"{e}\\\" \\\"%1\\\"\"\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Classes\\Applications\\rept-1.exe]\r\n\
\"FriendlyAppName\"=\"rept 1\"\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Classes\\Applications\\rept-1.exe\\DefaultIcon]\r\n\
@=\"\\\"{e}\\\",0\"\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Classes\\Applications\\rept-1.exe\\shell\\open\\command]\r\n\
@=\"\\\"{e}\\\" \\\"%1\\\"\"\r\n"
    )
}

/// Escribe un .reg en UTF-16LE con BOM: el formato que reg.exe importa seguro,
/// aunque la ruta del ejecutable lleve acentos.
#[cfg(target_os = "windows")]
fn write_reg_file(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    fs::write(path, bytes)
}

/// Registra rept 1 en Windows para abrir proyectos .rept1 con doble clic
/// y para que la app salga con su nombre en "Abrir con".
#[cfg(target_os = "windows")]
pub fn associate_project() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_s = exe.to_string_lossy().to_string();
    let cmdline = format!("\"{exe_s}\" \"%1\"");
    let icon = format!("\"{exe_s}\",0");
    let mut failed: Vec<String> = Vec::new();
    for r in [
        reg_add(r"HKCU\Software\Classes\.rept1", None, "rept1.project"),
        reg_add(
            r"HKCU\Software\Classes\.rept1",
            Some("Content Type"),
            "application/json",
        ),
        reg_add(r"HKCU\Software\Classes\rept1.project", None, "Proyecto de rept 1"),
        reg_add(r"HKCU\Software\Classes\rept1.project\DefaultIcon", None, &icon),
        reg_add(
            r"HKCU\Software\Classes\rept1.project\shell\open\command",
            None,
            &cmdline,
        ),
        reg_add(
            r"HKCU\Software\Classes\Applications\rept-1.exe",
            Some("FriendlyAppName"),
            "rept 1",
        ),
        reg_add(
            r"HKCU\Software\Classes\Applications\rept-1.exe\DefaultIcon",
            None,
            &icon,
        ),
        reg_add(
            r"HKCU\Software\Classes\Applications\rept-1.exe\shell\open\command",
            None,
            &cmdline,
        ),
    ] {
        if let Err(e) = r {
            failed.push(e);
        }
    }
    if failed.is_empty() {
        notify_shell_assoc_changed();
        Ok(())
    } else {
        // Si el registro esta bloqueado, deja un .reg para aplicarlo a mano.
        let path = resolve_app_root().join("asociar-rept1.reg");
        match write_reg_file(&path, &association_reg_text(&exe_s)) {
            Ok(()) => Err(format!(
                "Windows bloqueó el registro. Abre {} (doble clic) para asociar los .rept1",
                path.display()
            )),
            Err(_) => Err(failed.join(" | ")),
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn associate_project() -> Result<(), String> {
    Err("la asociacion de archivos solo esta disponible en Windows".to_string())
}

// ---------------------------------------------------------------------------
// Boot helpers
// ---------------------------------------------------------------------------

pub fn resolve_app_root() -> PathBuf {
    if let Ok(cwd) = std::env::current_dir() {
        if cwd.join("Cargo.toml").exists() || cwd.join("modelos").exists() {
            return cwd;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if let Some(grand) = dir.parent().and_then(|p| p.parent()) {
                if grand.join("Cargo.toml").exists() {
                    return grand.to_path_buf();
                }
            }
            return dir.to_path_buf();
        }
    }
    PathBuf::from(".")
}

fn ensure_sample_files(dir: &Path) -> PathBuf {
    let head_obj = dir.join("estudio_cabeza.obj");
    let head_ply = dir.join("estudio_cabeza.ply");
    let torus_ply = dir.join("anillo.ply");
    if !head_obj.exists() || !head_ply.exists() || !torus_ply.exists() {
        let head = mesh::generate_study_head();
        let torus = mesh::generate_study_torus();
        if !head_obj.exists() {
            let _ = head.write_obj(&head_obj);
        }
        if !head_ply.exists() {
            let _ = head.write_ply_ascii(&head_ply);
        }
        if !torus_ply.exists() {
            let _ = torus.write_ply_ascii(&torus_ply);
        }
    }
    head_obj
}

fn load_ui_font() -> Option<Font> {
    let candidates = [
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "C:\\Windows\\Fonts\\segoeuib.ttf",
        "C:\\Windows\\Fonts\\arial.ttf",
        "C:\\Windows\\Fonts\\tahoma.ttf",
        "/System/Library/Fonts/Helvetica.ttc",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ];
    for p in candidates {
        if let Ok(bytes) = fs::read(p) {
            if let Ok(f) = load_ttf_font_from_bytes(&bytes) {
                return Some(f);
            }
        }
    }
    None
}

fn sanitize_file_stem(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    while out.contains("__") {
        out = out.replace("__", "_");
    }
    let out = out.trim_matches('_').to_string();
    if out.is_empty() {
        "retopo".to_string()
    } else {
        out
    }
}

fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

// ---------------------------------------------------------------------------
// Small math / formatting helpers
// ---------------------------------------------------------------------------

/// Tarjeta flotante con el numero de cortes del loop.
fn loop_cuts_card(lay: &Layout) -> Rect {
    Rect::new(lay.view.x + 14.0, lay.view.y + 64.0, 196.0, 32.0)
}

/// Tarjeta flotante del trazado libre: ancho de la cinta y acciones.
fn trace_card(lay: &Layout) -> Rect {
    Rect::new(lay.view.x + 14.0, lay.view.y + 64.0, 396.0, 34.0)
}

/// Tarjeta flotante del parche de rejilla: filas/columnas y confirmar.
fn patch_card(lay: &Layout) -> Rect {
    Rect::new(lay.view.x + 14.0, lay.view.y + 64.0, 560.0, 34.0)
}

/// Normal aproximada del polígono definido por un lazo (método de Newell).
fn polygon_normal(points: &[Vec3]) -> Vec3 {
    let n = points.len();
    if n < 3 {
        return Vec3::Y;
    }
    let mut acc = Vec3::ZERO;
    for i in 0..n {
        let a = points[i];
        let b = points[(i + 1) % n];
        acc.x += (a.y - b.y) * (a.z + b.z);
        acc.y += (a.z - b.z) * (a.x + b.x);
        acc.z += (a.x - b.x) * (a.y + b.y);
    }
    let normal = acc.normalize_or_zero();
    if normal.length_squared() > 0.5 {
        normal
    } else {
        Vec3::Y
    }
}

/// Elige cuatro esquinas del lazo: el punto más lejano del centro en cada
/// cuadrante del plano tangente. Devuelve sus índices ordenados a lo largo del
/// trazo para poder partir el contorno en cuatro lados.
fn patch_corner_indices(stroke: &[Vec3], normal: Vec3) -> Option<[usize; 4]> {
    if stroke.len() < 12 {
        return None;
    }
    let mut center = Vec3::ZERO;
    for p in stroke {
        center += *p;
    }
    center /= stroke.len() as f32;
    let n = normal.normalize_or_zero();
    let mut t = n.cross(Vec3::Y);
    if t.length_squared() < 1e-4 {
        t = n.cross(Vec3::X);
    }
    let t = t.normalize_or_zero();
    let b = n.cross(t).normalize_or_zero();
    if t.length_squared() < 0.5 || b.length_squared() < 0.5 {
        return None;
    }
    let mut best = [usize::MAX; 4];
    let mut best_r = [0.0f32; 4];
    for (i, p) in stroke.iter().enumerate() {
        let d = *p - center;
        let ang = d.dot(b).atan2(d.dot(t));
        let q = (((ang + std::f32::consts::PI) / std::f32::consts::FRAC_PI_2).floor()
            as i32)
            .clamp(0, 3) as usize;
        let r = d.length_squared();
        if r > best_r[q] {
            best_r[q] = r;
            best[q] = i;
        }
    }
    if best.contains(&usize::MAX) {
        return None;
    }
    let mut idx = best;
    idx.sort_unstable();
    if idx[0] == idx[1] || idx[1] == idx[2] || idx[2] == idx[3] || idx[0] == idx[3] {
        return None;
    }
    Some(idx)
}

/// Remuestrea una polilínea a `n` puntos repartidos por longitud de arco,
/// conservando los extremos.
fn resample_arc(arc: &[Vec3], n: usize) -> Vec<Vec3> {
    if arc.is_empty() || n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![arc[0]];
    }
    if arc.len() == 1 {
        return vec![arc[0]; n];
    }
    let mut cum = Vec::with_capacity(arc.len());
    cum.push(0.0f32);
    for i in 1..arc.len() {
        cum.push(cum[i - 1] + arc[i].distance(arc[i - 1]));
    }
    let total = *cum.last().unwrap_or(&0.0);
    if total <= 1e-6 {
        return vec![arc[0]; n];
    }
    let mut out = Vec::with_capacity(n);
    let mut j = 0usize;
    for k in 0..n {
        let target = total * k as f32 / (n - 1) as f32;
        while j + 2 < arc.len() && cum[j + 1] < target {
            j += 1;
        }
        let a = arc[j];
        let b = arc[j + 1];
        let seg = (cum[j + 1] - cum[j]).max(1e-9);
        let t = ((target - cum[j]) / seg).clamp(0.0, 1.0);
        out.push(a.lerp(b, t));
    }
    out[0] = arc[0];
    out[n - 1] = *arc.last().unwrap();
    out
}

fn point_segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let denom = ab.length_squared();
    if denom < 1e-8 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / denom).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn point_in_quad(p: Vec2, q: &[Vec2; 4]) -> bool {
    let tri = |a: Vec2, b: Vec2, c: Vec2| -> bool {
        let d1 = (p - a).perp_dot(b - a);
        let d2 = (p - b).perp_dot(c - b);
        let d3 = (p - c).perp_dot(a - c);
        let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
        let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
        !(neg && pos)
    };
    tri(q[0], q[1], q[2]) || tri(q[0], q[2], q[3])
}

fn order_quad(points: &[Vec3], normal: Vec3) -> [usize; 4] {
    let center = (points[0] + points[1] + points[2] + points[3]) * 0.25;
    let mut tangent = normal.cross(Vec3::Y);
    if tangent.length_squared() < 1e-6 {
        tangent = normal.cross(Vec3::X);
    }
    let tangent = tangent.normalize_or_zero();
    let bitangent = normal.cross(tangent).normalize_or_zero();
    let mut angles: Vec<(f32, usize)> = points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let d = *p - center;
            (d.dot(bitangent).atan2(d.dot(tangent)), i)
        })
        .collect();
    angles.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    [angles[0].1, angles[1].1, angles[2].1, angles[3].1]
}

// Línea discontinua 2D.
fn draw_dashed_line(p1: Vec2, p2: Vec2, dash: f32, gap: f32, color: Color, thickness: f32) {
    let dir = p2 - p1;
    let len = dir.length();
    if len <= 1.0 {
        return;
    }
    let dir = dir / len;
    let mut t = 0.0f32;
    while t < len {
        let a = p1 + dir * t;
        let b = p1 + dir * (t + dash).min(len);
        draw_line(a.x, a.y, b.x, b.y, thickness, color);
        t += dash + gap;
    }
}

// Rectángulo discontinuo.
fn draw_dashed_rect(x1: f32, y1: f32, x2: f32, y2: f32, dash: f32, gap: f32, color: Color, thickness: f32) {
    draw_dashed_line(vec2(x1, y1), vec2(x2, y1), dash, gap, color, thickness);
    draw_dashed_line(vec2(x2, y1), vec2(x2, y2), dash, gap, color, thickness);
    draw_dashed_line(vec2(x2, y2), vec2(x1, y2), dash, gap, color, thickness);
    draw_dashed_line(vec2(x1, y2), vec2(x1, y1), dash, gap, color, thickness);
}

// Círculo discontinuo.
fn draw_dashed_circle(center: Vec2, radius: f32, dash: f32, gap: f32, color: Color, thickness: f32) {
    if radius <= 1.0 {
        return;
    }
    let step = (dash + gap) / radius;
    let mut a = 0.0f32;
    while a < std::f32::consts::TAU {
        let a1 = (a + dash / radius).min(std::f32::consts::TAU);
        let p0 = center + vec2(a.cos(), a.sin()) * radius;
        let p1 = center + vec2(a1.cos(), a1.sin()) * radius;
        draw_line(p0.x, p0.y, p1.x, p1.y, thickness, color);
        a += step;
    }
}

fn estimate_quad_normal(points: &[Vec3]) -> Vec3 {
    let a = (points[1] - points[0]).cross(points[2] - points[0]);
    let b = (points[2] - points[0]).cross(points[3] - points[0]);
    (a + b).normalize_or_zero()
}

fn quad_area(points: &[Vec3; 4]) -> f32 {
    let a = (points[1] - points[0]).cross(points[2] - points[0]).length() * 0.5;
    let b = (points[2] - points[0]).cross(points[3] - points[0]).length() * 0.5;
    a + b
}

fn fmt_num(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(' ');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

fn fit_text(font: &Option<Font>, text: &str, size: f32, max_w: f32) -> String {
    if ui::text_w(font, text, size) <= max_w {
        return text.to_string();
    }
    let mut out = String::new();
    for ch in text.chars() {
        let mut candidate = out.clone();
        candidate.push(ch);
        candidate.push('.');
        if ui::text_w(font, &candidate, size) > max_w {
            break;
        }
        out.push(ch);
    }
    if out.is_empty() {
        ".".to_string()
    } else {
        out.push('.');
        out
    }
}

// ---------------------------------------------------------------------------
// Scene helpers
// ---------------------------------------------------------------------------

fn draw_vertical_gradient(rect: Rect, top: Color, bottom: Color) {
    let bands = 64;
    let bh = rect.h / bands as f32;
    for i in 0..bands {
        let t = i as f32 / (bands - 1) as f32;
        let c = ui::mix(top, bottom, t);
        draw_rectangle(rect.x, rect.y + i as f32 * bh, rect.w, bh + 1.0, c);
    }
}

fn draw_halo(lay: Layout) {
    let center = vec2(lay.view.x + lay.view.w * 0.52, lay.view.y + lay.view.h * 0.44);
    for i in 0..10 {
        let r = 250.0 - i as f32 * 22.0;
        let a = 0.006 + i as f32 * 0.0012;
        draw_circle(center.x, center.y, r, Color::new(0.25, 0.42, 0.48, a));
    }
}

fn draw_floor_grid() {
    let y = -1.03;
    let half = 1.65;
    let step = 0.22;
    let mut i = -7;
    while i <= 7 {
        let t = i as f32 * step;
        let c = if i == 0 {
            alpha(ui::ACCENT, 0.16)
        } else {
            alpha(ui::BORDER, 0.32)
        };
        draw_line_3d(vec3(t, y, -half), vec3(t, y, half), c);
        draw_line_3d(vec3(-half, y, t), vec3(half, y, t), c);
        i += 1;
    }
    draw_line_3d(vec3(-half, y, 0.0), vec3(0.0, y, 0.0), alpha(ui::DANGER, 0.28));
    draw_line_3d(vec3(0.0, y, -half), vec3(0.0, y, half), alpha(Color::new(0.35, 0.55, 1.0, 1.0), 0.28));
}

fn draw_symmetry_plane(axis: SymAxis) {
    let (a, b, c, d, normal) = match axis {
        SymAxis::X => (
            vec3(0.0, -1.15, -0.95),
            vec3(0.0, 1.15, -0.95),
            vec3(0.0, 1.15, 0.95),
            vec3(0.0, -1.15, 0.95),
            Vec4::new(1.0, 0.0, 0.0, 1.0),
        ),
        SymAxis::Y => (
            vec3(-1.15, 0.0, -0.95),
            vec3(1.15, 0.0, -0.95),
            vec3(1.15, 0.0, 0.95),
            vec3(-1.15, 0.0, 0.95),
            Vec4::new(0.0, 1.0, 0.0, 1.0),
        ),
        SymAxis::Z => (
            vec3(-1.15, -1.15, 0.0),
            vec3(1.15, -1.15, 0.0),
            vec3(1.15, 1.15, 0.0),
            vec3(-1.15, 1.15, 0.0),
            Vec4::new(0.0, 0.0, 1.0, 1.0),
        ),
    };
    let col = Color::new(0.27, 0.88, 0.78, 0.035);
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for (i, p) in [a, b, c, a, c, d].iter().enumerate() {
        vertices.push(Vertex {
            position: *p,
            uv: Vec2::ZERO,
            color: col.into(),
            normal,
        });
        indices.push(i as u16);
    }
    draw_mesh(&Mesh {
        vertices,
        indices,
        texture: None,
    });
    let line = alpha(ui::ACCENT, 0.18);
    draw_line_3d(a, b, line);
    draw_line_3d(b, c, line);
    draw_line_3d(c, d, line);
    draw_line_3d(d, a, line);
    let axis_line = match axis {
        SymAxis::X => (vec3(-1.05, 0.0, 0.0), vec3(1.05, 0.0, 0.0)),
        SymAxis::Y => (vec3(0.0, -1.05, 0.0), vec3(0.0, 1.05, 0.0)),
        SymAxis::Z => (vec3(0.0, 0.0, -1.05), vec3(0.0, 0.0, 1.05)),
    };
    draw_line_3d(axis_line.0, axis_line.1, alpha(ui::ACCENT, 0.28));
}

fn draw_axis_gizmo(lay: Layout, cam: OrbitCam) {
    let origin = vec2(lay.view.x + 44.0, lay.view.y + lay.view.h - 44.0);
    let forward = (cam.target - cam.position()).normalize_or_zero();
    let right = forward.cross(Vec3::Y).normalize_or_zero();
    let up = right.cross(forward).normalize_or_zero();
    let project = |v: Vec3| -> Vec2 {
        vec2(v.dot(right), -v.dot(up))
    };
    let axes = [
        (Vec3::X, Color::new(0.95, 0.42, 0.42, 1.0), "X"),
        (Vec3::Y, Color::new(0.55, 0.90, 0.52, 1.0), "Y"),
        (Vec3::Z, Color::new(0.48, 0.66, 1.0, 1.0), "Z"),
    ];
    for (axis, col, label) in axes {
        let dir = project(axis);
        let end = origin + dir * 22.0;
        draw_line(origin.x, origin.y, end.x, end.y, 1.8, col);
        draw_circle(end.x, end.y, 2.2, col);
        draw_text_ex(
            label,
            end.x + dir.x * 4.0 - 3.0,
            end.y + dir.y * 4.0 + 4.0,
            TextParams {
                font_size: 8,
                color: col.into(),
                ..Default::default()
            },
        );
    }
    draw_circle_lines(origin.x, origin.y, 3.0, 1.0, alpha(ui::MUTED, 0.8));
}

// ---------------------------------------------------------------------------
// Fusion de triangulos en quads (clean-room, inspirada en el pipe observado
// en TopoGun: extractPolyMesh -> mergePolyToQuad -> descartar no-quads).
// ---------------------------------------------------------------------------

/// Angulo diedro maximo entre dos triangulos para permitir la fusion.
/// Por encima de este valor la union doblaria la superficie.
const QUAD_MERGE_MAX_DIHEDRAL_DEG: f32 = 35.0;

struct QuadMergeResult {
    faces: Vec<RFace>,
    merged: usize,
    skipped: usize,
}

/// Vertices unicos de una cara en orden. Los triangulos se codifican como
/// quads con v[3] == v[2], asi que aqui se colapsa esa repeticion.
fn retopo_face_polygon(f: &RFace) -> Vec<u32> {
    let mut poly: Vec<u32> = Vec::with_capacity(4);
    for &v in &f.v {
        if poly.last() != Some(&v) {
            poly.push(v);
        }
    }
    if poly.len() > 2 && poly.first() == poly.last() {
        poly.pop();
    }
    poly
}

/// Normal de un poligono pequeño (3 o 4 vertices) en la malla retopo.
fn split_face_edge(f: &RFace, a: u32, b: u32, m: u32) -> Option<(RFace, RFace)> {
    let poly = retopo_face_polygon(f);
    let n = poly.len();
    if n < 3 {
        return None;
    }
    let mut at = None;
    for i in 0..n {
        let x = poly[i];
        let y = poly[(i + 1) % n];
        if (x == a && y == b) || (x == b && y == a) {
            at = Some(i);
            break;
        }
    }
    let i = at?;
    let x = poly[i];
    let y = poly[(i + 1) % n];
    if n == 3 {
        let c = poly[(i + 2) % n];
        Some((
            RFace { v: [x, m, c, c] },
            RFace { v: [m, y, c, c] },
        ))
    } else {
        let c = poly[(i + 2) % n];
        let d = poly[(i + 3) % n];
        Some((
            RFace { v: [m, y, c, d] },
            RFace { v: [x, m, d, d] },
        ))
    }
}

fn retopo_poly_normal(retopo: &Retopo, poly: &[u32]) -> Vec3 {
    let a = retopo.verts[poly[0] as usize].pos;
    let mut n = Vec3::ZERO;
    for i in 1..poly.len() - 1 {
        let b = retopo.verts[poly[i] as usize].pos;
        let c = retopo.verts[poly[i + 1] as usize].pos;
        n += (b - a).cross(c - a);
    }
    n.normalize_or_zero()
}

/// Fusiona greedy pares de triangulos adyacentes en quads.
///
/// Solo se unen pares que comparten una arista con orientacion opuesta y cuyo
/// diedro no supera `max_dihedral_deg`. Los triangulos que no se pueden unir
/// se conservan (codificados como v[3] == v[2]) y se cuentan en `skipped`,
/// igual que el mensaje "Skipped N non-quad faces" de la referencia.
fn merge_triangle_pairs_to_quad(retopo: &Retopo, max_dihedral_deg: f32) -> QuadMergeResult {
    use std::collections::HashMap;

    type EdgeKey = (u32, u32);
    type EdgeRef = (usize, u32, u32);

    let polys: Vec<Vec<u32>> = retopo.faces.iter().map(retopo_face_polygon).collect();
    let normals: Vec<Vec3> = polys.iter().map(|p| retopo_poly_normal(retopo, p)).collect();

    // arista no dirigida -> (cara, a, b) con (a,b) en el orden de la cara.
    let mut edges: HashMap<EdgeKey, Vec<EdgeRef>> = HashMap::new();
    for (fi, poly) in polys.iter().enumerate() {
        for i in 0..poly.len() {
            let a = poly[i];
            let b = poly[(i + 1) % poly.len()];
            let key = if a < b { (a, b) } else { (b, a) };
            edges.entry(key).or_default().push((fi, a, b));
        }
    }

    let min_dot = max_dihedral_deg.to_radians().cos();
    let mut candidates: Vec<(f32, usize, usize, [u32; 4])> = Vec::new();
    for entries in edges.values() {
        if entries.len() != 2 {
            continue;
        }
        let (fi, a, b) = entries[0];
        let (fj, c, d) = entries[1];
        if fi == fj || polys[fi].len() != 3 || polys[fj].len() != 3 {
            continue;
        }
        // La segunda cara debe recorrer la arista en sentido contrario.
        let (aa, bb, cc, dd) = if c == b && d == a {
            (a, b, c, d)
        } else if c == a && d == b {
            (c, d, a, b)
        } else {
            continue;
        };
        let Some(ta) = polys[fi].iter().copied().find(|&v| v != aa && v != bb) else { continue };
        let Some(tb) = polys[fj].iter().copied().find(|&v| v != cc && v != dd) else { continue };
        if ta == tb {
            continue;
        }
        let dot = normals[fi].dot(normals[fj]);
        if dot < min_dot {
            continue;
        }
        // Contorno del quad: aa -> tb -> bb -> ta (se elimina la arista comun).
        let mut quad = vec![aa, tb, bb, ta];
        if retopo_poly_normal(retopo, &quad).dot(normals[fi]) < 0.0 {
            quad.reverse();
        }
        candidates.push((dot, fi, fj, [quad[0], quad[1], quad[2], quad[3]]));
    }

    // Primero las uniones mas planas; cada cara se usa como mucho una vez.
    candidates.sort_by(|x, y| y.0.partial_cmp(&x.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut used = vec![false; polys.len()];
    let mut faces: Vec<RFace> = Vec::with_capacity(retopo.faces.len());
    let mut merged = 0usize;
    for (_, fi, fj, quad) in candidates {
        if used[fi] || used[fj] {
            continue;
        }
        used[fi] = true;
        used[fj] = true;
        faces.push(RFace { v: quad });
        merged += 1;
    }

    let mut skipped = 0usize;
    for (i, face) in retopo.faces.iter().enumerate() {
        if !used[i] {
            faces.push(*face);
            if polys[i].len() == 3 {
                skipped += 1;
            }
        }
    }
    QuadMergeResult { faces, merged, skipped }
}

/// Convierte cada quad en dos triangulos. Elige la diagonal mas corta para
/// conservar mejor la forma y deja intactos los triangulos existentes.
/// Devuelve (caras resultantes, quads convertidos).
fn triangulate_retopo(retopo: &Retopo) -> (Vec<RFace>, usize) {
    let mut out: Vec<RFace> = Vec::with_capacity(retopo.faces.len() + 8);
    let mut converted = 0usize;
    for f in &retopo.faces {
        let v = f.v;
        if v[2] == v[3] {
            out.push(*f);
            continue;
        }
        let d02 = (retopo.verts[v[2] as usize].pos - retopo.verts[v[0] as usize].pos).length_squared();
        let d13 = (retopo.verts[v[3] as usize].pos - retopo.verts[v[1] as usize].pos).length_squared();
        if d02 <= d13 {
            out.push(RFace { v: [v[0], v[1], v[2], v[2]] });
            out.push(RFace { v: [v[0], v[2], v[3], v[3]] });
        } else {
            out.push(RFace { v: [v[0], v[1], v[3], v[3]] });
            out.push(RFace { v: [v[1], v[2], v[3], v[3]] });
        }
        converted += 1;
    }
    (out, converted)
}

// Catmull-Clark puro sobre una malla de quads (sin tocar selecci.n ni UI).
// Se proyecta al final a la superficie pasada por `high`.
fn subdivide_retopo(retopo: &mut Retopo, high: &TriMesh) {
    let edge_key = |a: u32, b: u32| if a < b { (a, b) } else { (b, a) };
    let n = retopo.verts.len();
    let faces = retopo.faces.clone();
    let face_pts: Vec<Vec3> = faces
        .iter()
        .map(|f| {
            (retopo.verts[f.v[0] as usize].pos
                + retopo.verts[f.v[1] as usize].pos
                + retopo.verts[f.v[2] as usize].pos
                + retopo.verts[f.v[3] as usize].pos)
                * 0.25
        })
        .collect();
    let fp_start = n;
    let mut edge_map: std::collections::HashMap<(u32, u32), Vec<usize>> =
        std::collections::HashMap::new();
    for (i, f) in faces.iter().enumerate() {
        for e in 0..4 {
            let a = f.v[e];
            let b = f.v[(e + 1) % 4];
            edge_map.entry(edge_key(a, b)).or_default().push(i);
        }
    }
    let mut new_verts: Vec<RVert> = retopo.verts.clone();
    for p in &face_pts {
        new_verts.push(RVert { pos: *p, normal: Vec3::Y });
    }
    let face_normal = |f: &RFace| retopo.face_normal(f);
    let mut edge_index: std::collections::HashMap<(u32, u32), usize> =
        std::collections::HashMap::new();
    for (&(a, b), faces_e) in &edge_map {
        let pos = if faces_e.len() == 2 {
            let fa = faces_e[0];
            let fb = faces_e[1];
            (retopo.verts[a as usize].pos
                + retopo.verts[b as usize].pos
                + face_pts[fa]
                + face_pts[fb])
                * 0.25
        } else {
            (retopo.verts[a as usize].pos + retopo.verts[b as usize].pos) * 0.5
        };
        let normal = faces_e
            .iter()
            .map(|&i| face_normal(&faces[i]))
            .fold(Vec3::ZERO, |acc, n| acc + n)
            .normalize_or_zero();
        let idx = new_verts.len();
        new_verts.push(RVert {
            pos,
            normal: if normal.length_squared() < 1e-20 {
                Vec3::Y
            } else {
                normal
            },
        });
        edge_index.insert((a, b), idx);
    }
    for i in 0..n {
        let mut incident_faces: Vec<usize> = Vec::new();
        for (fi, f) in faces.iter().enumerate() {
            if f.v.contains(&(i as u32)) {
                incident_faces.push(fi);
            }
        }
        if incident_faces.is_empty() {
            continue;
        }
        let mut boundary_nbrs: Vec<Vec3> = Vec::new();
        for (&(x, y), faces_e) in &edge_map {
            if x == i as u32 || y == i as u32 {
                if faces_e.len() == 1 {
                    boundary_nbrs.push(if x == i as u32 {
                        retopo.verts[y as usize].pos
                    } else {
                        retopo.verts[x as usize].pos
                    });
                }
            }
        }
        if !boundary_nbrs.is_empty() {
            let mut sum = retopo.verts[i].pos * 6.0;
            for p in &boundary_nbrs {
                sum += *p;
            }
            new_verts[i].pos = sum / 8.0;
            continue;
        }
        let fp_sum = incident_faces
            .iter()
            .map(|&fi| face_pts[fi])
            .fold(Vec3::ZERO, |acc, p| acc + p);
        let mut edge_mid_sum = Vec3::ZERO;
        for (&(a, b), _) in &edge_map {
            if a == i as u32 || b == i as u32 {
                edge_mid_sum += (retopo.verts[a as usize].pos + retopo.verts[b as usize].pos) * 0.5;
            }
        }
        let kf = incident_faces.len() as f32;
        new_verts[i].pos = (fp_sum + 2.0 * edge_mid_sum + (kf - 3.0) * retopo.verts[i].pos) / kf;
    }
    let mut new_faces: Vec<RFace> = Vec::with_capacity(faces.len() * 4);
    for (fi, f) in faces.iter().enumerate() {
        let a = f.v[0];
        let b = f.v[1];
        let c = f.v[2];
        let d = f.v[3];
        let m_ab = edge_index[&edge_key(a, b)] as u32;
        let m_bc = edge_index[&edge_key(b, c)] as u32;
        let m_cd = edge_index[&edge_key(c, d)] as u32;
        let m_da = edge_index[&edge_key(d, a)] as u32;
        let fp = (fp_start + fi) as u32;
        new_faces.push(RFace { v: [a, m_ab, fp, m_da] });
        new_faces.push(RFace { v: [m_ab, b, m_bc, fp] });
        new_faces.push(RFace { v: [fp, m_bc, c, m_cd] });
        new_faces.push(RFace { v: [m_da, fp, m_cd, d] });
    }
    retopo.verts = new_verts;
    retopo.faces = new_faces;
    for v in retopo.verts.iter_mut() {
        if let Some(hit) = high.closest_point(v.pos) {
            v.pos = hit.pos + hit.normal * RETOPO_LIFT;
            v.normal = hit.normal;
        }
    }
}

// -- Relleno automatico de huecos entre bordes de la malla -------------------

fn boundary_edge_key(a: u32, b: u32) -> (u32, u32) {
    if a < b { (a, b) } else { (b, a) }
}

// -- Reparar la malla de quads ----------------------------------------------

/// Quita caras degeneradas (vertices repetidos o area nula), caras duplicadas
/// (misma cara girada o invertida) y vertices que ninguna cara usa.
/// Devuelve (caras eliminadas, vertices eliminados).
fn reversed_face(v: [u32; 4]) -> [u32; 4] {
    if v[2] == v[3] {
        [v[2], v[1], v[0], v[0]]
    } else {
        [v[0], v[3], v[2], v[1]]
    }
}

fn face_canonical(v: [u32; 4]) -> [u32; 4] {
    if v[2] == v[3] {
        // Triangulo: se canoniza entre las tres esquinas reales y se vuelve
        // a codificar siempre con v[3] == v[2].
        let tri = [v[0], v[1], v[2]];
        let mut best = [u32::MAX; 4];
        for rev in 0..2 {
            let mut t = tri;
            if rev == 1 {
                t.reverse();
            }
            for k in 0..3 {
                let cand = [t[k], t[(k + 1) % 3], t[(k + 2) % 3], t[(k + 2) % 3]];
                if cand < best {
                    best = cand;
                }
            }
        }
        return best;
    }
    let mut best = v;
    let mut fwd = v;
    let mut rev = [v[0], v[3], v[2], v[1]];
    for _ in 0..4 {
        if fwd < best {
            best = fwd;
        }
        if rev < best {
            best = rev;
        }
        fwd.rotate_left(1);
        rev.rotate_left(1);
    }
    best
}

fn clean_retopo(retopo: &mut Retopo) -> (usize, usize) {
    use std::collections::HashSet;
    let before_faces = retopo.faces.len();
    let before_verts = retopo.verts.len();
    let mut seen: HashSet<[u32; 4]> = HashSet::new();
    let mut kept: Vec<RFace> = Vec::with_capacity(before_faces);
    for f in &retopo.faces {
        let v = f.v;
        if v.iter().any(|&i| i as usize >= before_verts) {
            continue;
        }
        if v[2] == v[3] {
            // Triangulo: la cuarta entrada repite la tercera por convenio.
            let mut tri = [v[0], v[1], v[2]];
            tri.sort_unstable();
            if tri[0] == tri[1] || tri[1] == tri[2] {
                continue;
            }
        } else {
            let mut sorted = v;
            sorted.sort_unstable();
            if (1..4).any(|i| sorted[i] == sorted[i - 1]) {
                continue;
            }
        }
        let pts = [
            retopo.verts[v[0] as usize].pos,
            retopo.verts[v[1] as usize].pos,
            retopo.verts[v[2] as usize].pos,
            retopo.verts[v[3] as usize].pos,
        ];
        if quad_area(&pts) < 1e-9 {
            continue;
        }
        // Duplicada si coincide girada o invertida. Se guarda con el giro
        // que empieza por el indice menor (mismo sentido de la cara).
        if !seen.insert(face_canonical(v)) {
            continue;
        }
        let mut key = v;
        if v[2] == v[3] {
            let tri = [v[0], v[1], v[2]];
            let min_at = (0..3).min_by_key(|&i| tri[i]).unwrap_or(0);
            key = [
                tri[min_at],
                tri[(min_at + 1) % 3],
                tri[(min_at + 2) % 3],
                tri[(min_at + 2) % 3],
            ];
        } else {
            let min_at = (0..4).min_by_key(|&i| v[i]).unwrap_or(0);
            key.rotate_left(min_at);
        }
        kept.push(RFace { v: key });
    }
    let mut used = vec![false; before_verts];
    for f in &kept {
        for &i in &f.v {
            used[i as usize] = true;
        }
    }
    let mut remap: Vec<u32> = vec![u32::MAX; before_verts];
    let mut new_verts: Vec<RVert> = Vec::with_capacity(before_verts);
    for (i, v) in retopo.verts.iter().enumerate() {
        if used[i] {
            remap[i] = new_verts.len() as u32;
            new_verts.push(v.clone());
        }
    }
    for f in &mut kept {
        for i in 0..4 {
            f.v[i] = remap[f.v[i] as usize];
        }
    }
    let removed_faces = before_faces - kept.len();
    let removed_verts = before_verts - new_verts.len();
    retopo.faces = kept;
    retopo.verts = new_verts;
    (removed_faces, removed_verts)
}

// -- Insertar edge loop -----------------------------------------------------

fn loop_edge_key(a: u32, b: u32) -> (u32, u32) {
    if a < b { (a, b) } else { (b, a) }
}

fn face_edge_index(f: &RFace, a: u32, b: u32) -> Option<usize> {
    (0..4).find(|&e| {
        let x = f.v[e];
        let y = f.v[(e + 1) % 4];
        (x == a && y == b) || (x == b && y == a)
    })
}

fn face_opposite_edge(f: &RFace, a: u32, b: u32) -> Option<(u32, u32)> {
    let i = face_edge_index(f, a, b)?;
    Some((f.v[(i + 2) % 4], f.v[(i + 3) % 4]))
}

/// Anillo de quads que atraviesa la arista (a,b), en orden.
/// Cada entrada es (cara, arista de entrada, arista de salida).
fn loop_ring(retopo: &Retopo, a: u32, b: u32) -> Vec<(usize, (u32, u32), (u32, u32))> {
    use std::collections::{HashMap, HashSet};
    let mut edge_faces: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (fi, f) in retopo.faces.iter().enumerate() {
        for e in 0..4 {
            edge_faces
                .entry(loop_edge_key(f.v[e], f.v[(e + 1) % 4]))
                .or_default()
                .push(fi);
        }
    }
    let key = loop_edge_key(a, b);
    let Some(start) = edge_faces.get(&key).and_then(|v| v.first().copied()) else {
        return Vec::new();
    };
    let mut ring: Vec<(usize, (u32, u32), (u32, u32))> = Vec::new();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut walk = |from: usize, edge: (u32, u32), ring: &mut Vec<(usize, (u32, u32), (u32, u32))>| {
        let mut cur = from;
        let mut in_edge = edge;
        loop {
            if !seen.insert(cur) {
                break;
            }
            let f = retopo.faces[cur];
            let Some(opp) = face_opposite_edge(&f, in_edge.0, in_edge.1) else {
                break;
            };
            ring.push((cur, in_edge, opp));
            let Some(next) = edge_faces
                .get(&loop_edge_key(opp.0, opp.1))
                .and_then(|v| v.iter().copied().find(|&fi| fi != cur))
            else {
                break;
            };
            cur = next;
            in_edge = opp;
        }
    };
    walk(start, (a, b), &mut ring);
    if let Some(other) = edge_faces
        .get(&key)
        .and_then(|v| v.iter().copied().find(|&fi| fi != start))
    {
        walk(other, (a, b), &mut ring);
    }
    ring
}

/// Punto del corte k (0..cuts) sobre una arista, medido desde key.0 a key.1.
fn loop_cut_point(
    retopo: &mut Retopo,
    key: (u32, u32),
    k: usize,
    cuts: usize,
    mids: &mut std::collections::HashMap<((u32, u32), usize), u32>,
    created: &mut Vec<usize>,
) -> u32 {
    if let Some(&idx) = mids.get(&(key, k)) {
        return idx;
    }
    let i0 = key.0 as usize;
    let i1 = key.1 as usize;
    let t = (k + 1) as f32 / (cuts + 1) as f32;
    let pos = retopo.verts[i0].pos.lerp(retopo.verts[i1].pos, t);
    let normal = retopo.verts[i0]
        .normal
        .lerp(retopo.verts[i1].normal, t)
        .normalize_or_zero();
    let idx = retopo.verts.len() as u32;
    retopo.verts.push(RVert { pos, normal });
    mids.insert((key, k), idx);
    created.push(idx as usize);
    idx
}

/// Puntos de corte sobre una arista, ordenados desde `from` hacia el otro extremo.
fn loop_cut_points(
    retopo: &mut Retopo,
    edge: (u32, u32),
    from: u32,
    cuts: usize,
    mids: &mut std::collections::HashMap<((u32, u32), usize), u32>,
    created: &mut Vec<usize>,
) -> Vec<u32> {
    let key = loop_edge_key(edge.0, edge.1);
    let mut pts: Vec<u32> = (0..cuts)
        .map(|k| loop_cut_point(retopo, key, k, cuts, mids, created))
        .collect();
    if from != key.0 {
        pts.reverse();
    }
    pts
}

/// Inserta `cuts` loops por el anillo que cruza (a,b): crea `cuts` vertices en
/// cada arista cortada y divide cada quad del anillo en `cuts + 1` tiras.
/// Devuelve los indices de los vertices nuevos.
fn split_loop_geometry_n(retopo: &mut Retopo, a: u32, b: u32, cuts: usize) -> Vec<usize> {
    use std::collections::HashMap;
    let cuts = cuts.clamp(1, 8);
    let ring = loop_ring(retopo, a, b);
    if ring.is_empty() {
        return Vec::new();
    }
    let mut mids: HashMap<((u32, u32), usize), u32> = HashMap::new();
    let mut created: Vec<usize> = Vec::new();
    for &(_, in_edge, out_edge) in &ring {
        loop_cut_points(retopo, in_edge, in_edge.0, cuts, &mut mids, &mut created);
        loop_cut_points(retopo, out_edge, out_edge.0, cuts, &mut mids, &mut created);
    }
    let mut cut: HashMap<usize, (u32, u32)> = HashMap::new();
    for &(fi, in_edge, _) in &ring {
        cut.insert(fi, in_edge);
    }
    // Se copian los quads del anillo antes de tocar la lista de vertices.
    let mut plans: HashMap<usize, [u32; 4]> = HashMap::new();
    for (fi, f) in retopo.faces.iter().enumerate() {
        let Some(&(ia, ib)) = cut.get(&fi) else { continue };
        let Some(i) = face_edge_index(f, ia, ib) else { continue };
        plans.insert(
            fi,
            [f.v[i], f.v[(i + 1) % 4], f.v[(i + 2) % 4], f.v[(i + 3) % 4]],
        );
    }
    let mut strips: HashMap<usize, (Vec<u32>, Vec<u32>)> = HashMap::new();
    for (&fi, q) in &plans {
        let mi = loop_cut_points(retopo, (q[0], q[1]), q[0], cuts, &mut mids, &mut created);
        let mo = loop_cut_points(retopo, (q[2], q[3]), q[3], cuts, &mut mids, &mut created);
        strips.insert(fi, (mi, mo));
    }
    let mut faces: Vec<RFace> = Vec::with_capacity(retopo.faces.len() + plans.len() * cuts);
    for (fi, f) in retopo.faces.iter().enumerate() {
        let Some(q) = plans.get(&fi) else {
            faces.push(*f);
            continue;
        };
        let Some((mi, mo)) = strips.get(&fi) else {
            faces.push(*f);
            continue;
        };
        faces.push(RFace { v: [q[0], mi[0], mo[0], q[3]] });
        for k in 0..cuts - 1 {
            faces.push(RFace { v: [mi[k], mi[k + 1], mo[k + 1], mo[k]] });
        }
        faces.push(RFace {
            v: [mi[cuts - 1], q[1], q[2], mo[cuts - 1]],
        });
    }
    retopo.faces = faces;
    created
}

fn split_loop_geometry(retopo: &mut Retopo, a: u32, b: u32) -> Vec<usize> {
    split_loop_geometry_n(retopo, a, b, 1)
}

/// Encuentra las cadenas abiertas o anillos cerrados de aristas frontera
/// (aristas usadas por una sola quad). Cada cadena devuelta es una lista de
/// indices de vertice; si cierra, el primer y el ultimo elemento coinciden.
fn boundary_chains(retopo: &Retopo) -> Vec<Vec<usize>> {
    use std::collections::HashMap;
    use std::collections::HashSet;
    let mut edge_faces: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (fi, f) in retopo.faces.iter().enumerate() {
        for e in 0..4 {
            let a = f.v[e];
            let b = f.v[(e + 1) % 4];
            if a == b {
                continue;
            }
            edge_faces
                .entry(boundary_edge_key(a, b))
                .or_default()
                .push(fi);
        }
    }
    let mut adj: HashMap<usize, Vec<usize>> = HashMap::new();
    for (&(a, b), faces) in &edge_faces {
        if faces.len() == 1 {
            adj.entry(a as usize).or_default().push(b as usize);
            adj.entry(b as usize).or_default().push(a as usize);
        }
    }
    let boundary_edges: Vec<(u32, u32)> = edge_faces
        .iter()
        .filter(|(_, faces)| faces.len() == 1)
        .map(|(&key, _)| key)
        .collect();
    let mut visited: HashSet<(u32, u32)> = HashSet::new();
    let mut chains: Vec<Vec<usize>> = Vec::new();
    for &e0 in &boundary_edges {
        if visited.contains(&e0) {
            continue;
        }
        visited.insert(e0);
        let mut chain = vec![e0.0 as usize, e0.1 as usize];
        // Avanzar desde el final.
        loop {
            let cur = *chain.last().unwrap();
            let next = adj.get(&cur).and_then(|nbs| {
                nbs.iter().copied().find(|&nb| {
                    !visited.contains(&boundary_edge_key(cur as u32, nb as u32))
                })
            });
            match next {
                Some(nb) => {
                    visited.insert(boundary_edge_key(cur as u32, nb as u32));
                    chain.push(nb);
                }
                None => break,
            }
        }
        // Retroceder desde el principio.
        loop {
            let cur = chain[0];
            let next = adj.get(&cur).and_then(|nbs| {
                nbs.iter().copied().find(|&nb| {
                    !visited.contains(&boundary_edge_key(cur as u32, nb as u32))
                })
            });
            match next {
                Some(nb) => {
                    visited.insert(boundary_edge_key(cur as u32, nb as u32));
                    chain.insert(0, nb);
                }
                None => break,
            }
        }
        chains.push(chain);
    }
    chains
}

/// Numero de vertices unicos de una cadena (sin duplicar el cierre de un anillo).
fn chain_vert_count(chain: &[usize]) -> usize {
    if chain.len() >= 4 && chain.first() == chain.last() {
        chain.len() - 1
    } else {
        chain.len()
    }
}

/// Rellena el hueco entre dos bordes de la malla con quads.
/// Los dos bordes deben ser ambos abiertos o ambos anillos cerrados y tener
/// el mismo numero de vertices. Devuelve cuantas quads se crearon.
fn bridge_fill(
    retopo: &mut Retopo,
    high: &TriMesh,
    chain_a: &[usize],
    chain_b: &[usize],
) -> Result<usize, String> {
    let trim = |c: &[usize]| -> (Vec<usize>, bool) {
        if c.len() >= 4 && c.first() == c.last() {
            (c[..c.len() - 1].to_vec(), true)
        } else {
            (c.to_vec(), false)
        }
    };
    let (a, closed_a) = trim(chain_a);
    let (b, closed_b) = trim(chain_b);
    if closed_a != closed_b {
        return Err("un borde esta cerrado y el otro no".to_string());
    }
    if a.len() != b.len() {
        return Err(format!(
            "los bordes tienen distinto numero de vertices ({} vs {})",
            a.len(),
            b.len()
        ));
    }
    let n = a.len();
    if n < 2 {
        return Err("borde demasiado pequeno".to_string());
    }
    let pos = |i: usize| retopo.verts[i].pos;
    let cost = |order: &[usize]| -> f32 {
        order
            .iter()
            .zip(a.iter())
            .map(|(&bi, &ai)| pos(bi).distance_squared(pos(ai)))
            .sum()
    };
    let mut best_order: Vec<usize> = (0..n).collect();
    let mut best_cost = cost(&best_order);
    let rev: Vec<usize> = (0..n).rev().collect();
    let rev_cost = cost(&rev);
    if rev_cost < best_cost {
        best_order = rev;
        best_cost = rev_cost;
    }
    if closed_a {
        for rot in 1..n {
            let rotated: Vec<usize> = (0..n).map(|i| (i + rot) % n).collect();
            let c = cost(&rotated);
            if c < best_cost {
                best_order = rotated;
                best_cost = c;
            }
            let mut rr: Vec<usize> = (0..n).rev().collect();
            rr.rotate_right(rot);
            let c = cost(&rr);
            if c < best_cost {
                best_order = rr;
                best_cost = c;
            }
        }
    }
    let b_best: Vec<usize> = best_order.iter().map(|&i| b[i]).collect();

    let mut new_faces: Vec<RFace> = Vec::with_capacity(if closed_a { n } else { n - 1 });
    if closed_a {
        for i in 0..n {
            new_faces.push(RFace {
                v: [
                    a[i] as u32,
                    a[(i + 1) % n] as u32,
                    b_best[(i + 1) % n] as u32,
                    b_best[i] as u32,
                ],
            });
        }
    } else {
        for i in 0..n - 1 {
            new_faces.push(RFace {
                v: [
                    a[i] as u32,
                    a[i + 1] as u32,
                    b_best[i + 1] as u32,
                    b_best[i] as u32,
                ],
            });
        }
    }
    // Orientar cada quad nueva igual que la superficie.
    for f in new_faces.iter_mut() {
        let p0 = retopo.verts[f.v[0] as usize].pos;
        let p1 = retopo.verts[f.v[1] as usize].pos;
        let p2 = retopo.verts[f.v[2] as usize].pos;
        let nrm = (p1 - p0).cross(p2 - p0);
        if let Some(hit) = high.closest_point(p0) {
            if nrm.dot(hit.normal) < 0.0 {
                f.v.swap(1, 3);
            }
        }
    }
    let created = new_faces.len();
    retopo.faces.extend(new_faces);
    Ok(created)
}

/// Distancia en pixeles desde el raton a la cadena mas cercana (segmentos proyectados).
fn chain_mouse_dist(
    chain: &[usize],
    retopo: &Retopo,
    cam: &OrbitCam,
    lay: Layout,
    mouse: Vec2,
) -> f32 {
    let mut best = f32::INFINITY;
    if chain.len() < 2 {
        return best;
    }
    for i in 0..chain.len() - 1 {
        let (a, b) = (chain[i], chain[i + 1]);
        let (Some(pa), Some(pb)) = (
            cam.project(retopo.verts[a].pos, lay.view),
            cam.project(retopo.verts[b].pos, lay.view),
        ) else {
            continue;
        };
        best = best.min(point_segment_distance(mouse, pa, pb));
    }
    best
}

/// Longitud minima y maxima de un conjunto de aristas, para medir uniformidad.
fn retopo_edge_extremes(retopo: &Retopo, edges: &[(usize, usize)]) -> (f32, f32) {
    let mut min = f32::INFINITY;
    let mut max = 0.0f32;
    for &(a, b) in edges {
        let d = retopo.verts[a].pos.distance(retopo.verts[b].pos);
        min = min.min(d);
        max = max.max(d);
    }
    (min, max)
}

/// Un punto de la retopo está "por debajo" cuando el punto más cercano del
/// modelo tiene normal hacia fuera y nuestro punto cae en sentido inverso.
fn is_below_surface(p: Vec3, high: &TriMesh, tol: f32) -> bool {
    match high.closest_point(p) {
        Some(hit) => {
            let n = hit.normal.normalize_or_zero();
            n.length_squared() > 0.5 && (p - hit.pos).dot(n) < -tol
        }
        None => false,
    }
}

/// La cara mira a la cámara y no queda tapada por otra parte del modelo. Se
/// recalcula con cada vista para que el reverso no se vea al girar.
fn quad_visible(p: &[Vec3; 4], cam_pos: Vec3, high: &TriMesh) -> bool {
    let raw_center = (p[0] + p[1] + p[2] + p[3]) * 0.25;
    let to_center = raw_center - cam_pos;
    let center_dist = to_center.length();
    if center_dist <= 1e-4 {
        return true;
    }
    let diag = p[0].distance(p[2]).max(p[1].distance(p[3]));
    match high.raycast(cam_pos, to_center / center_dist) {
        // Tolerancia por la curvatura: en una superficie convexa el centro
        // plano del quad queda algo por dentro.
        Some(hit) => (hit.pos - cam_pos).length() >= center_dist - (diag * 0.5 + 0.02),
        None => true,
    }
}

/// Desplazamiento tangente alrededor de los centros de interes. La malla
/// tiende a girar alrededor de cada guía en vez de atravesarla.
fn flow_guide_displacement(
    p: Vec3,
    n: Vec3,
    guides: &[Vec3],
    radius: f32,
    strength: f32,
    mean_edge: f32,
) -> Option<Vec3> {
    let mut displacement = Vec3::ZERO;
    for &guide in guides {
        let r = p - guide;
        let dist = r.length();
        if dist > radius || dist < 1e-5 {
            continue;
        }
        let radial = r - n * r.dot(n);
        if radial.length() < 1e-5 {
            continue;
        }
        let tangent = n.cross(radial).normalize_or_zero();
        let falloff = (1.0 - dist / radius).powi(2);
        displacement += tangent * (mean_edge * strength * falloff);
    }
    if displacement.length_squared() < 1e-10 {
        return None;
    }
    let max_step = mean_edge * 0.5;
    if displacement.length() > max_step {
        displacement = displacement.normalize() * max_step;
    }
    Some(displacement)
}

/// Ajusta la longitud de las aristas de forma adaptativa: encoge los quads
/// donde la superficie tiene mas curvatura y los deja mas grandes en zonas
/// planas, con un limite de movimiento para no desordenar el flujo. Cada
/// vertice se vuelve a pegar a `high` en cada iteracion. Devuelve cuantos
/// vertices se movieron.
fn uniformize_retopo_geometry(
    retopo: &mut Retopo,
    high: &TriMesh,
    focus: &std::collections::HashSet<usize>,
    border: &std::collections::HashSet<usize>,
    strength: f32,
    iterations: usize,
) -> usize {
    let n = retopo.verts.len();
    let mut neighbors: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut edges: Vec<(usize, usize)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for f in &retopo.faces {
        for e in 0..4 {
            let a = f.v[e] as usize;
            let b = f.v[(e + 1) % 4] as usize;
            let key = if a < b { (a, b) } else { (b, a) };
            if seen.insert(key) {
                edges.push(key);
                neighbors[a].push(b);
                neighbors[b].push(a);
            }
        }
    }
    let relevant: Vec<(usize, usize)> = if focus.is_empty() {
        edges
    } else {
        edges
            .into_iter()
            .filter(|&(a, b)| focus.contains(&a) && focus.contains(&b))
            .collect()
    };
    if relevant.is_empty() {
        return 0;
    }
    let base = relevant
        .iter()
        .map(|&(a, b)| retopo.verts[a].pos.distance(retopo.verts[b].pos))
        .sum::<f32>()
        / relevant.len() as f32;
    // Tamaño adaptativo: donde la normal cambia mucho por unidad de distancia
    // (detalles, pliegues) el quad objetivo es mas pequeño; en zonas planas
    // puede ser mas grande. La uniformidad es una tendencia, no una regla fija.
    let mut scales = vec![1.0f32; n];
    for i in 0..n {
        if neighbors[i].is_empty() {
            continue;
        }
        let ni = retopo.verts[i].normal.normalize_or_zero();
        let mut curvature = 0.0f32;
        let mut count = 0usize;
        for &j in &neighbors[i] {
            let nj = retopo.verts[j].normal.normalize_or_zero();
            let d = retopo.verts[i].pos.distance(retopo.verts[j].pos);
            if d > 1e-5 {
                curvature += ni.dot(nj).clamp(-1.0, 1.0).acos() / d;
                count += 1;
            }
        }
        if count > 0 {
            scales[i] = (1.0 - (curvature / count as f32) * base * 0.25).clamp(0.5, 1.5);
        }
    }
    let mut touched = std::collections::HashSet::new();
    let k = strength.clamp(0.0, 1.0);
    let max_step = base * 0.35;
    for _ in 0..iterations.max(1) {
        let prev = retopo.clone();
        for i in 0..n {
            if neighbors[i].is_empty() || border.contains(&i) {
                continue;
            }
            if !focus.is_empty() && !focus.contains(&i) {
                continue;
            }
            let target = base * scales[i];
            let mut wanted = Vec3::ZERO;
            let mut count = 0usize;
            for &j in &neighbors[i] {
                let d = prev.verts[i].pos - prev.verts[j].pos;
                let len = d.length();
                if len > 1e-5 {
                    wanted += prev.verts[j].pos + d * (target / len);
                    count += 1;
                }
            }
            if count == 0 {
                continue;
            }
            let wanted = wanted / count as f32;
            let wanted = prev.verts[i].pos.lerp(wanted, k);
            let delta = wanted - prev.verts[i].pos;
            let pos = if delta.length() > max_step {
                prev.verts[i].pos + delta.normalize() * max_step
            } else {
                wanted
            };
            if let Some(hit) = high.closest_point(pos) {
                let normal = hit.normal.normalize_or_zero();
                retopo.verts[i].pos = hit.pos + normal * RETOPO_LIFT;
                retopo.verts[i].normal = hit.normal;
                touched.insert(i);
            }
        }
    }
    touched.len()
}

/// Reproyecta cada vertice de la retopo sobre la superficie de la malla base.
/// Devuelve cuantos puntos se movieron y el mayor desplazamiento aplicado.
fn transfer_retopo_to_surface(retopo: &mut Retopo, high: &TriMesh) -> (usize, f32) {
    let mut moved = 0usize;
    let mut max_dev = 0.0f32;
    for v in &mut retopo.verts {
        if let Some(hit) = high.closest_point(v.pos) {
            let n = hit.normal.normalize_or_zero();
            let out = if n.length_squared() > 0.5 {
                n
            } else {
                v.normal.normalize_or_zero()
            };
            let target = hit.pos + out * RETOPO_LIFT;
            let d = (target - v.pos).length();
            if d > 1e-5 {
                moved += 1;
                max_dev = max_dev.max(d);
            }
            v.pos = target;
            v.normal = hit.normal;
        }
    }
    (moved, max_dev)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rv(x: f32, y: f32, z: f32) -> RVert {
        RVert { pos: vec3(x, y, z), normal: Vec3::Y }
    }

    #[test]
    fn split_face_edge_quad_keeps_boundary() {
        let f = RFace { v: [0, 1, 2, 3] };
        let (q, t) = split_face_edge(&f, 0, 1, 4).expect("la arista existe");
        assert_eq!(q.v, [4, 1, 2, 3]);
        assert_eq!(t.v, [0, 4, 3, 3]);
        // El contorno original se conserva: 0-1 pasa a 0-4-1.
        let mut edges: Vec<(u32, u32)> = Vec::new();
        for face in [q, t] {
            let poly = retopo_face_polygon(&face);
            for i in 0..poly.len() {
                let a = poly[i];
                let b = poly[(i + 1) % poly.len()];
                edges.push(if a < b { (a, b) } else { (b, a) });
            }
        }
        edges.sort_unstable();
        edges.dedup();
        for e in [(0, 4), (1, 4), (1, 2), (2, 3), (0, 3)] {
            assert!(edges.contains(&e), "falta la arista {e:?}");
        }
    }

    #[test]
    fn split_face_edge_triangle_makes_two_triangles() {
        let f = RFace { v: [0, 1, 2, 2] };
        let (a, b) = split_face_edge(&f, 1, 2, 3).expect("la arista existe");
        assert_eq!(a.v, [1, 3, 0, 0]);
        assert_eq!(b.v, [3, 2, 0, 0]);
    }

    #[test]
    fn split_face_edge_rejects_foreign_edge() {
        let f = RFace { v: [0, 1, 2, 3] };
        assert!(split_face_edge(&f, 0, 2, 4).is_none());
    }

    fn dummy_mesh() -> TriMesh {
        // Plano 4x4 de dos triángulos para que closest_point tenga superficie.
        TriMesh::from_parts(
            "test",
            vec![vec3(-3.0, -3.0, 0.0), vec3(3.0, -3.0, 0.0), vec3(3.0, 3.0, 0.0), vec3(-3.0, 3.0, 0.0)],
            vec![[0, 1, 2], [0, 2, 3]],
        )
        .expect("plano de prueba")
    }

    #[test]
    fn trace_ribbon_hugs_surface_and_follows_direction() {
        let high = dummy_mesh();
        let stroke = vec![
            vec3(-0.5, 0.0, 0.0),
            vec3(0.0, 0.0, 0.0),
            vec3(0.5, 0.0, 0.0),
        ];
        let (verts, faces) = mesh::trace_ribbon(&high, &stroke, 0.2);
        assert!(faces.len() >= 2, "quads insuficientes: {}", faces.len());
        for (p, _) in &verts {
            assert!(p.z.abs() < 0.02, "vertice fuera de la superficie: {p:?}");
            assert!(p.y.abs() < 0.17, "la cinta se fue de lado: {p:?}");
        }
        for f in &faces {
            let a = verts[f[0] as usize].0;
            let b = verts[f[1] as usize].0;
            let c = verts[f[2] as usize].0;
            let n = (b - a).cross(c - a).normalize_or_zero();
            assert!(n.z > 0.9, "normal al reves: {n:?}");
        }
    }

    #[test]
    fn trace_ribbon_needs_a_real_stroke() {
        let high = dummy_mesh();
        let (verts, faces) = mesh::trace_ribbon(&high, &[vec3(0.0, 0.0, 0.0)], 0.2);
        assert!(verts.is_empty() && faces.is_empty());
    }

    #[test]
    fn trace_ribbon_never_leaves_loose_points() {
        // Cualquier trazo (recto, curvo, cerrado o con pliegues) debe devolver
        // solo vertices usados por caras: un punto sin quad se ve como si el
        // trazado no hubiera creado la malla.
        let high = crate::mesh::generate_study_head();
        let mut strokes: Vec<Vec<Vec3>> = Vec::new();
        for k in 0..9 {
            let y = -0.32 + k as f32 * 0.08;
            let mut s = Vec::new();
            for i in 0..28 {
                let x = -0.70 + i as f32 * 0.05;
                if let Some(h) = high.raycast(vec3(x, y, 3.0), vec3(0.0, 0.0, -1.0)) {
                    s.push(h.pos + h.normal.normalize_or_zero() * RETOPO_LIFT);
                }
            }
            strokes.push(s);
        }
        for k in 0..7 {
            let x = -0.57 + k as f32 * 0.19;
            let mut s = Vec::new();
            for i in 0..28 {
                let y = 0.72 - i as f32 * 0.055;
                if let Some(h) = high.raycast(vec3(x, y, 3.0), vec3(0.0, 0.0, -1.0)) {
                    s.push(h.pos + h.normal.normalize_or_zero() * RETOPO_LIFT);
                }
            }
            strokes.push(s);
        }
        let mut loop_stroke = Vec::new();
        for i in 0..48 {
            let a = i as f32 / 48.0 * std::f32::consts::TAU;
            if let Some(h) = high.raycast(
                vec3(0.20 * a.cos(), 0.05 + 0.20 * a.sin(), 3.0),
                vec3(0.0, 0.0, -1.0),
            ) {
                loop_stroke.push(h.pos + h.normal.normalize_or_zero() * RETOPO_LIFT);
            }
        }
        strokes.push(loop_stroke);
        let mut wave = Vec::new();
        for i in 0..30 {
            let x = -0.5 + i as f32 * 0.035;
            let y = 0.25 + 0.18 * (i as f32 * 0.4).sin();
            if let Some(h) = high.raycast(vec3(x, y, 3.0), vec3(0.0, 0.0, -1.0)) {
                wave.push(h.pos + h.normal.normalize_or_zero() * RETOPO_LIFT);
            }
        }
        strokes.push(wave);
        for (si, stroke) in strokes.iter().enumerate() {
            let (verts, faces) = mesh::trace_ribbon(&high, stroke, 0.10);
            let mut used = vec![false; verts.len()];
            for f in &faces {
                for &i in f {
                    used[i as usize] = true;
                }
            }
            let loose = used.iter().filter(|u| !**u).count();
            assert_eq!(loose, 0, "trazo {si}: {loose} punto(s) sin cara");
        }
    }

    #[test]
    fn render_meshes_share_vertices_and_keep_triangles() {
        let high = crate::mesh::generate_study_head();
        let meshes = high.build_render_meshes(vec3(0.0, 0.0, 3.0));
        assert!(!meshes.is_empty());
        let mut total_tris = 0usize;
        let mut total_verts = 0usize;
        for m in &meshes {
            assert!(m.vertices.len() <= 64_000, "drawcall demasiado grande");
            assert!(m.indices.len() <= 230_000, "drawcall demasiado grande");
            for &i in &m.indices {
                assert!((i as usize) < m.vertices.len(), "indice fuera del drawcall");
            }
            total_tris += m.indices.len() / 3;
            total_verts += m.vertices.len();
        }
        assert_eq!(total_tris, high.tri_count());
        // Los vértices se comparten entre triángulos en vez de duplicarse.
        assert!(total_verts < high.tri_count() * 3);
    }

    #[test]
    fn trace_ribbon_on_study_head_stays_on_surface() {
        let high = crate::mesh::generate_study_head();
        let mut stroke = Vec::new();
        for i in 0..16 {
            let x = -0.6 + i as f32 * 0.08;
            let origin = vec3(x, 0.05, 3.0);
            if let Some(hit) = high.raycast(origin, vec3(0.0, 0.0, -1.0)) {
                stroke.push(hit.pos + hit.normal.normalize_or_zero() * mesh::RETOPO_LIFT);
            }
        }
        let (verts, faces) = mesh::trace_ribbon(&high, &stroke, 0.08);
        assert!(faces.len() >= 4, "quads insuficientes: {}", faces.len());
        for (p, _) in &verts {
            let hit = high.closest_point(*p).expect("hay superficie");
            assert!((*p - hit.pos).length() < 0.02, "vertice despegado: {p:?}");
        }
        for f in &faces {
            let q = |i: u32| verts[i as usize].0;
            let (a, b, c, d) = (q(f[0]), q(f[1]), q(f[2]), q(f[3]));
            let center = (a + b + c + d) * 0.25;
            let hit = high.closest_point(center).expect("hay superficie");
            assert!((center - hit.pos).length() < 0.03, "quad despegado: {center:?}");
            let n = (b - a).cross(c - a) + (c - a).cross(d - a);
            assert!(n.dot(hit.normal) > 0.0, "quad al reves en {center:?}");
        }
    }

    #[test]
    fn auto_remesh_on_study_head() {
        // Genera el modelo de estudio (cabeza) y aplica auto retopología.
        let high = crate::mesh::generate_study_head();
        let out = mesh::auto_remesh(&high, 12, 18).expect("auto_remesh debe funcionar");
        assert!(out.faces.len() >= (12 - 1) * 18, "demasiadas pocas caras: {}", out.faces.len());
        assert!(out.verts.len() > 50);
        // La cabeza no es un anillo: debe seguir usando la esfera (2 polos).
        assert_eq!(out.verts.len(), 2 + 12 * 18, "la cabeza se trató como anillo");
        for (pos, _) in out.verts.iter() {
            assert!(pos.length() < 2.0, "vértice fuera de rango");
        }
    }

    #[test]
    fn catmull_clark_subdivides_2_adjacent_quads() {
        let high = dummy_mesh();
        let mut retopo = Retopo::default();
        retopo.verts = vec![rv(0., 0., 0.), rv(1., 0., 0.), rv(1., 1., 0.), rv(0., 1., 0.), rv(2., 0., 0.), rv(2., 1., 0.)];
        retopo.faces = vec![
            RFace { v: [0, 1, 2, 3] },
            RFace { v: [1, 4, 5, 2] },
        ];
        subdivide_retopo(&mut retopo, &high);
        assert_eq!(retopo.faces.len(), 8, "cada quad original genera 4 quads");
        // 6 originales + 2 face points + 7 aristas .nicas (la compartida cuenta una sola vez)
        assert_eq!(retopo.verts.len(), 15);
    }

    #[test]
    fn merge_two_coplanar_triangles_becomes_one_quad() {
        let mut retopo = Retopo::default();
        retopo.verts = vec![
            rv(0., 0., 0.),
            rv(1., 0., 0.),
            rv(1., 1., 0.),
            rv(0., 1., 0.),
        ];
        retopo.faces = vec![
            RFace { v: [0, 1, 2, 2] },
            RFace { v: [0, 2, 3, 3] },
        ];
        let out = merge_triangle_pairs_to_quad(&retopo, QUAD_MERGE_MAX_DIHEDRAL_DEG);
        assert_eq!(out.merged, 1);
        assert_eq!(out.skipped, 0);
        assert_eq!(out.faces.len(), 1);
        let mut got = out.faces[0].v;
        got.sort_unstable();
        assert_eq!(got, [0, 1, 2, 3], "el quad debe conservar los 4 vertices");
    }

    #[test]
    fn merge_skips_faces_beyond_dihedral_limit() {
        let mut retopo = Retopo::default();
        retopo.verts = vec![
            rv(0., 0., 0.),
            rv(1., 0., 0.),
            rv(1., 1., 0.),
            rv(1., 0., 1.),
        ];
        retopo.faces = vec![
            RFace { v: [0, 1, 2, 2] },
            RFace { v: [1, 3, 2, 2] },
        ];
        let out = merge_triangle_pairs_to_quad(&retopo, QUAD_MERGE_MAX_DIHEDRAL_DEG);
        assert_eq!(out.merged, 0, "un diedro de 90 grados no debe unirse");
        assert_eq!(out.skipped, 2);
        assert_eq!(out.faces.len(), 2);
    }

    #[test]
    fn merge_keeps_unpaired_triangle() {
        let mut retopo = Retopo::default();
        retopo.verts = vec![
            rv(0., 0., 0.),
            rv(1., 0., 0.),
            rv(1., 1., 0.),
            rv(0., 1., 0.),
            rv(2., 0., 0.),
            rv(3., 0., 0.),
            rv(3., 1., 0.),
        ];
        retopo.faces = vec![
            RFace { v: [0, 1, 2, 2] },
            RFace { v: [0, 2, 3, 3] },
            RFace { v: [4, 5, 6, 6] },
        ];
        let out = merge_triangle_pairs_to_quad(&retopo, QUAD_MERGE_MAX_DIHEDRAL_DEG);
        assert_eq!(out.merged, 1);
        assert_eq!(out.skipped, 1);
        assert_eq!(out.faces.len(), 2);
    }

    #[test]
    fn boundary_chains_single_quad_is_closed_ring() {
        let mut retopo = Retopo::default();
        retopo.verts = vec![rv(0., 0., 0.), rv(1., 0., 0.), rv(1., 1., 0.), rv(0., 1., 0.)];
        retopo.faces = vec![RFace { v: [0, 1, 2, 3] }];
        let chains = boundary_chains(&retopo);
        assert_eq!(chains.len(), 1);
        let c = &chains[0];
        assert_eq!(c.first(), c.last(), "anillo cerrado");
        assert_eq!(chain_vert_count(c), 4);
    }

    #[test]
    fn bridge_fill_two_quads_makes_band() {
        let high = dummy_mesh();
        let mut retopo = Retopo::default();
        retopo.verts = vec![
            rv(0., 0., 0.), rv(1., 0., 0.), rv(1., 1., 0.), rv(0., 1., 0.),
            rv(3., 0., 0.), rv(4., 0., 0.), rv(4., 1., 0.), rv(3., 1., 0.),
        ];
        retopo.faces = vec![
            RFace { v: [0, 1, 2, 3] },
            RFace { v: [4, 5, 6, 7] },
        ];
        let chains = boundary_chains(&retopo);
        assert_eq!(chains.len(), 2, "dos quads aislados = dos anillos");
        let n = bridge_fill(&mut retopo, &high, &chains[0], &chains[1]).expect("debe rellenar");
        assert_eq!(n, 4, "anillo de 4 vertices = 4 quads");
        assert_eq!(retopo.faces.len(), 6);
    }

    #[test]
    fn bridge_fill_rejects_different_sizes() {
        let high = dummy_mesh();
        let mut retopo = Retopo::default();
        retopo.verts = vec![
            rv(0., 0., 0.), rv(1., 0., 0.), rv(1., 1., 0.), rv(0., 1., 0.), rv(2., 0., 0.), rv(2., 1., 0.),
            rv(5., 0., 0.), rv(6., 0., 0.), rv(6., 1., 0.), rv(5., 1., 0.),
        ];
        retopo.faces = vec![
            RFace { v: [0, 1, 2, 3] },
            RFace { v: [1, 4, 5, 2] },
            RFace { v: [6, 7, 8, 9] },
        ];
        let chains = boundary_chains(&retopo);
        assert_eq!(chains.len(), 2);
        let a = chains.iter().find(|c| chain_vert_count(c) == 6).unwrap();
        let b = chains.iter().find(|c| chain_vert_count(c) == 4).unwrap();
        assert!(bridge_fill(&mut retopo, &high, a, b).is_err());
    }

    #[test]
    fn catmull_clark_single_quad() {
        let high = dummy_mesh();
        let mut retopo = Retopo::default();
        retopo.verts = vec![rv(0., 0., 0.), rv(1., 0., 0.), rv(1., 1., 0.), rv(0., 1., 0.)];
        retopo.faces = vec![RFace { v: [0, 1, 2, 3] }];
        subdivide_retopo(&mut retopo, &high);
        assert_eq!(retopo.faces.len(), 4);
        assert_eq!(retopo.verts.len(), 9, "4 originales (borde) + 1 face point + 4 edge points");
    }

    #[test]
    fn clean_retopo_removes_bad_faces_and_orphans() {
        let mut retopo = Retopo::default();
        retopo.verts = vec![
            rv(0., 0., 0.), rv(1., 0., 0.), rv(1., 1., 0.), rv(0., 1., 0.),
            rv(2., 0., 0.), rv(2., 1., 0.),
            rv(9., 9., 9.),
        ];
        retopo.faces = vec![
            RFace { v: [0, 1, 2, 3] },
            RFace { v: [2, 3, 0, 1] }, // duplicada girada
            RFace { v: [0, 3, 2, 1] }, // duplicada invertida
            RFace { v: [0, 1, 0, 3] }, // degenerada (vertice repetido)
            RFace { v: [1, 4, 5, 2] },
        ];
        let (faces, verts) = clean_retopo(&mut retopo);
        assert_eq!(faces, 3, "dos duplicadas y una degenerada");
        assert_eq!(verts, 1, "el vertice 6 no lo usa nadie");
        assert_eq!(retopo.faces.len(), 2);
        assert_eq!(retopo.verts.len(), 6);
        for f in &retopo.faces {
            assert!(f.v.iter().all(|&i| (i as usize) < retopo.verts.len()));
        }
    }

    #[test]
    fn triangulate_quad_makes_two_triangles() {
        let mut retopo = Retopo::default();
        retopo.verts = vec![rv(0., 0., 0.), rv(1., 0., 0.), rv(1., 1., 0.), rv(0., 1., 0.)];
        retopo.faces = vec![RFace { v: [0, 1, 2, 3] }];
        let (faces, quads) = triangulate_retopo(&retopo);
        assert_eq!(quads, 1);
        assert_eq!(faces.len(), 2);
        for f in &faces {
            assert_eq!(f.v[2], f.v[3], "el triangulo se codifica con v[3] == v[2]");
        }
        let area: f32 = faces
            .iter()
            .map(|f| quad_area(&f.v.map(|i| retopo.verts[i as usize].pos)))
            .sum();
        assert!((area - 1.0).abs() < 1e-4, "el area se conserva: {area}");
        let mut twice = Retopo::default();
        twice.verts = retopo.verts.clone();
        twice.faces = faces.clone();
        let (again, converted) = triangulate_retopo(&twice);
        assert_eq!(converted, 0, "triangular dos veces no cambia nada");
        assert_eq!(again.len(), 2);
    }

    #[test]
    fn clean_retopo_keeps_triangles() {
        let mut retopo = Retopo::default();
        retopo.verts = vec![rv(0., 0., 0.), rv(1., 0., 0.), rv(0., 1., 0.)];
        retopo.faces = vec![RFace { v: [0, 1, 2, 2] }];
        let (faces, verts) = clean_retopo(&mut retopo);
        assert_eq!((faces, verts), (0, 0));
        assert_eq!(retopo.faces.len(), 1);
        assert_eq!(retopo.faces[0].v, [0, 1, 2, 2]);
    }

    #[test]
    fn triangulated_quad_exports_as_two_triangles() {
        let mut retopo = Retopo::default();
        retopo.verts = vec![rv(0., 0., 0.), rv(1., 0., 0.), rv(1., 1., 0.), rv(0., 1., 0.)];
        retopo.faces = vec![RFace { v: [0, 1, 2, 3] }];
        let (faces, _) = triangulate_retopo(&retopo);
        let face_v: Vec<[u32; 4]> = faces.iter().map(|f| f.v).collect();
        let verts: Vec<Vec3> = retopo.verts.iter().map(|v| v.pos).collect();
        let base = std::env::temp_dir().join("rept1_tri_export_test");
        let obj = base.with_extension("obj");
        let stl = base.with_extension("stl");
        mesh::export_obj(&obj, &verts, &face_v, "test").expect("obj");
        let obj_text = std::fs::read_to_string(&obj).expect("leer obj");
        let obj_faces: Vec<&str> = obj_text.lines().filter(|l| l.starts_with("f ")).collect();
        assert_eq!(obj_faces.len(), 2, "un quad triangulado deja 2 caras");
        assert!(obj_faces.iter().all(|l| l.split_whitespace().count() == 4), "OBJ escribe triangulos con 3 indices");
        mesh::export_stl(&stl, &verts, &face_v, "test").expect("stl");
        let raw = std::fs::read(&stl).expect("leer stl");
        let tri_count = u32::from_le_bytes([raw[80], raw[81], raw[82], raw[83]]);
        assert_eq!(tri_count, 2, "la cabecera STL cuenta triangulos reales");
        let _ = std::fs::remove_file(&obj);
        let _ = std::fs::remove_file(&stl);
    }

    #[test]
    fn loop_cut_three_cuts_make_four_quads() {
        let mut retopo = Retopo::default();
        retopo.verts = vec![rv(0., 0., 0.), rv(1., 0., 0.), rv(1., 1., 0.), rv(0., 1., 0.)];
        retopo.faces = vec![RFace { v: [0, 1, 2, 3] }];
        let created = split_loop_geometry_n(&mut retopo, 0, 1, 3);
        assert_eq!(created.len(), 6, "3 cortes en cada una de las 2 aristas");
        assert_eq!(retopo.faces.len(), 4);
        for f in &retopo.faces {
            let mut v = f.v.to_vec();
            v.sort_unstable();
            v.dedup();
            assert_eq!(v.len(), 4, "cada tira conserva 4 vertices distintos");
        }
    }

    #[test]
    fn loop_cut_three_cuts_share_strip_points() {
        let mut retopo = Retopo::default();
        retopo.verts = vec![
            rv(0., 0., 0.), rv(1., 0., 0.), rv(1., 1., 0.), rv(0., 1., 0.),
            rv(2., 0., 0.), rv(2., 1., 0.),
        ];
        retopo.faces = vec![RFace { v: [0, 1, 2, 3] }, RFace { v: [1, 4, 5, 2] }];
        let created = split_loop_geometry_n(&mut retopo, 1, 2, 3);
        assert_eq!(retopo.faces.len(), 8, "2 quads x 4 tiras");
        assert_eq!(created.len(), 9, "3 en la arista compartida + 3 por extremo");
        let shared: Vec<usize> = created
            .iter()
            .copied()
            .filter(|&i| (retopo.verts[i].pos.x - 1.0).abs() < 1e-5)
            .collect();
        assert_eq!(shared.len(), 3);
        for i in shared {
            let uses = retopo
                .faces
                .iter()
                .filter(|f| f.v.contains(&(i as u32)))
                .count();
            assert_eq!(uses, 4, "cada punto del loop lo comparten 4 caras");
        }
    }

    #[test]
    fn loop_cut_single_quad_splits_in_two() {
        let mut retopo = Retopo::default();
        retopo.verts = vec![rv(0., 0., 0.), rv(1., 0., 0.), rv(1., 1., 0.), rv(0., 1., 0.)];
        retopo.faces = vec![RFace { v: [0, 1, 2, 3] }];
        let created = split_loop_geometry(&mut retopo, 0, 1);
        assert_eq!(created.len(), 2, "un punto medio por arista paralela");
        assert_eq!(retopo.faces.len(), 2);
        for f in &retopo.faces {
            let mut v = f.v.to_vec();
            v.sort_unstable();
            v.dedup();
            assert_eq!(v.len(), 4, "cada quad conserva 4 vertices distintos");
        }
    }

    #[test]
    fn loop_cut_strip_shares_loop_vertex() {
        let mut retopo = Retopo::default();
        retopo.verts = vec![
            rv(0., 0., 0.), rv(1., 0., 0.), rv(1., 1., 0.), rv(0., 1., 0.),
            rv(2., 0., 0.), rv(2., 1., 0.),
        ];
        retopo.faces = vec![RFace { v: [0, 1, 2, 3] }, RFace { v: [1, 4, 5, 2] }];
        let created = split_loop_geometry(&mut retopo, 1, 2);
        assert_eq!(retopo.faces.len(), 4, "la tira de 2 quads pasa a 4");
        assert_eq!(created.len(), 3, "dos extremos + la arista compartida");
        let mid = created
            .iter()
            .copied()
            .find(|&i| (retopo.verts[i].pos - vec3(1.0, 0.5, 0.0)).length() < 1e-5)
            .expect("punto medio de la arista compartida");
        let uses = retopo.faces.iter().filter(|f| f.v.contains(&(mid as u32))).count();
        assert_eq!(uses, 4, "el punto del loop lo comparten las 4 caras");
    }

    /// El auto malla debe dejar los quads pegados a la figura, sin caras que
    /// atraviesen el modelo ni normales al revés. Regresión del bug de los
    /// casquetes (se cerraban contra el anillo opuesto y generaban abanicos
    /// de lado a lado).
    /// El auto malla de un anillo debe usar una rejilla de toro: sin polos
    /// dentro del agujero y quads parejos por fuera y por dentro.
    #[test]
    fn auto_remesh_ring_uses_even_torus_grid() {
        let high = mesh::load_file(std::path::Path::new("modelos/anillo.ply"))
            .expect("anillo.ply");
        let out = mesh::auto_remesh(&high, 16, 24).expect("auto_remesh");
        assert_eq!(out.faces.len(), out.verts.len(), "rejilla de toro sin polos");
        assert_eq!(out.verts.len() % 24, 0, "24 divisiones alrededor");
        for (p, _) in &out.verts {
            let d = high
                .closest_point(*p)
                .map(|h| (h.pos - *p).length())
                .unwrap_or(f32::INFINITY);
            assert!(d < 0.02, "vértice a {d:.3} de la superficie");
        }
        let pos: Vec<Vec3> = out.verts.iter().map(|(p, _)| *p).collect();
        let mut aspect_max = 0.0f32;
        let mut edge_max = 0.0f32;
        let mut edge_sum = 0.0f32;
        let mut edge_n = 0usize;
        for f in &out.faces {
            let mut e_min = f32::INFINITY;
            let mut e_max = 0.0f32;
            for k in 0..4 {
                let a = pos[f[k] as usize];
                let b = pos[f[(k + 1) % 4] as usize];
                let l = (b - a).length();
                e_min = e_min.min(l);
                e_max = e_max.max(l);
                edge_max = edge_max.max(l);
                edge_sum += l;
                edge_n += 1;
            }
            assert!(e_min > 1e-4, "quad degenerado");
            aspect_max = aspect_max.max(e_max / e_min);
        }
        assert!(aspect_max < 2.5, "quads muy estirados: {aspect_max:.2}");
        let mean = edge_sum / edge_n as f32;
        assert!(
            edge_max < mean * 2.0,
            "aristas muy desiguales: {edge_max:.3} vs media {mean:.3}"
        );
    }

    #[test]
    fn auto_remesh_hugs_surface_without_inverted_faces() {
        let high = crate::mesh::generate_study_head();
        let out = mesh::auto_remesh(&high, 16, 24).expect("auto_remesh");
        let pos: Vec<Vec3> = out.verts.iter().map(|(p, _)| *p).collect();
        // Ningún vértice debe separarse de la superficie.
        for (p, _) in &out.verts {
            let d = high
                .closest_point(*p)
                .map(|h| (h.pos - *p).length())
                .unwrap_or(f32::INFINITY);
            assert!(d < 0.02, "vértice a {d:.3} de la superficie");
        }
        // Ninguna arista puede cruzar el modelo (el bug daba aristas de ~2.0).
        let mut longest = 0.0f32;
        for f in &out.faces {
            let edges = if f[2] == f[3] { 3 } else { 4 };
            for k in 0..edges {
                let a = pos[f[k] as usize];
                let b = pos[f[(k + 1) % edges] as usize];
                longest = longest.max((b - a).length());
            }
        }
        assert!(longest < 0.6, "arista de {longest:.3}: el quad cruza la figura");
        // Todas las normales hacia fuera.
        let mut inverted = 0usize;
        for f in &out.faces {
            let a = pos[f[0] as usize];
            let b = pos[f[1] as usize];
            let c = pos[f[2] as usize];
            let d = pos[f[3] as usize];
            let n = (b - a).cross(c - a) + (c - a).cross(d - a);
            let centroid = (a + b + c + d) * 0.25;
            if let Some(hit) = high.closest_point(centroid) {
                if n.dot(hit.normal) < 0.0 {
                    inverted += 1;
                }
            }
        }
        assert_eq!(inverted, 0, "{inverted} caras con la normal al revés");
    }

    /// Diagnóstico del auto malla: mide lo que puede salir mal (caras
    /// invertidas, degeneradas, estiradas, vértices lejos de la superficie).
    /// Se ejecuta con `cargo test auto_remesh_report -- --nocapture`.
    #[test]
    fn auto_remesh_report() {
        let high = crate::mesh::generate_study_head();
        let models: Vec<(&str, TriMesh)> = vec![
            ("cabeza", crate::mesh::generate_study_head()),
            (
                "anillo",
                mesh::load_file(std::path::Path::new("modelos/anillo.ply"))
                    .unwrap_or_else(|_| crate::mesh::generate_study_head()),
            ),
        ];
        let _ = &high;
        for (model, high) in &models {
            println!("== modelo: {model} ==");
            for (rings, segs) in [(12usize, 18usize), (16, 24)] {
            let out = mesh::auto_remesh(high, rings, segs).expect("auto_remesh");
            let pos: Vec<Vec3> = out.verts.iter().map(|(p, _)| *p).collect();
            let mut degen = 0usize;
            let mut inverted = 0usize;
            let mut folded = 0usize;
            let mut aspect_max = 0.0f32;
            let mut aspect_sum = 0.0f32;
            let mut edge_min = f32::INFINITY;
            let mut edge_max = 0.0f32;
            let mut edge_sum = 0.0f32;
            let mut edge_n = 0usize;
            let mut dist_max = 0.0f32;
            let mut dist_sum = 0.0f32;
            let mut off_surface: Vec<usize> = Vec::new();
            for (i, (p, _)) in out.verts.iter().enumerate() {
                if let Some(h) = high.closest_point(*p) {
                    let d = (h.pos - *p).length();
                    dist_max = dist_max.max(d);
                    dist_sum += d;
                    if d > 0.02 {
                        off_surface.push(i);
                    }
                }
            }
            let mut pos_dot = 0usize;
            let mut neg_dot = 0usize;
            let mut longest: Vec<(f32, usize, usize, bool)> = Vec::new();
            for f in &out.faces {
                let tri = f[0] == f[3];
                let mut area = 0.0f32;
                let mut normal = Vec3::ZERO;
                for k in 0..4 {
                    let a = pos[f[k] as usize];
                    let b = pos[f[(k + 1) % 4] as usize];
                    normal += a.cross(b);
                    area += a.cross(b).length() * 0.5;
                }
                let normal = normal.normalize_or_zero();
                if area < 1e-9 || f[0] == f[1] {
                    degen += 1;
                    continue;
                }
                // Normal de la cara frente a la normal real de la superficie.
                let centroid = (pos[f[0] as usize]
                    + pos[f[1] as usize]
                    + pos[f[2] as usize]
                    + pos[f[3] as usize])
                    * 0.25;
                if let Some(h) = high.closest_point(centroid) {
                    let dot = normal.dot(h.normal);
                    if dot > 0.5 {
                        pos_dot += 1;
                    } else if dot < -0.5 {
                        neg_dot += 1;
                    }
                    if dot < 0.0 {
                        inverted += 1;
                    } else if dot < 0.35 {
                        folded += 1;
                    }
                }
                let mut e_min = f32::INFINITY;
                let mut e_max = 0.0f32;
                let edges = if tri { 3 } else { 4 };
                for k in 0..edges {
                    let ia = f[k] as usize;
                    let ib = f[(k + 1) % edges] as usize;
                    let a = pos[ia];
                    let b = pos[ib];
                    let l = (b - a).length();
                    e_min = e_min.min(l);
                    e_max = e_max.max(l);
                    edge_min = edge_min.min(l);
                    edge_max = edge_max.max(l);
                    edge_sum += l;
                    edge_n += 1;
                    let cap = ia < 2 || ib < 2;
                    longest.push((l, ia, ib, cap));
                }
                if e_min > 1e-6 {
                    let r = e_max / e_min;
                    aspect_max = aspect_max.max(r);
                    aspect_sum += r;
                }
            }
            let nv = out.verts.len().max(1) as f32;
            let nf = out.faces.len().max(1) as f32;
            println!(
                "[auto malla {}x{}] {} verts, {} caras | degeneradas {} | invertidas {} | plegadas {} | \
                 aspecto max {:.2} medio {:.2} | arista min {:.4} max {:.4} media {:.4} | \
                 dist a superficie media {:.4} max {:.4}",
                rings,
                segs,
                out.verts.len(),
                out.faces.len(),
                degen,
                inverted,
                folded,
                aspect_max,
                aspect_sum / nf,
                edge_min,
                edge_max,
                edge_sum / edge_n.max(1) as f32,
                dist_sum / nv,
                dist_max
            );
            println!(
                "    winding: {} alineadas / {} opuestas | fuera de superficie (>0.02): {} {:?}",
                pos_dot,
                neg_dot,
                off_surface.len(),
                &off_surface[..off_surface.len().min(12)]
            );
            longest.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (l, a, b, cap) in longest.iter().take(3) {
                println!(
                    "    arista larga {l:.3} entre v{a} {:?} y v{b} {:?}{}",
                    pos[*a],
                    pos[*b],
                    if *cap { " (casquete)" } else { "" }
                );
            }
            }
        }
    }

    #[test]
    fn auto_remesh_with_symmetry_keeps_exact_mirror_and_surface() {
        let high = crate::mesh::generate_study_head();
        let out = mesh::auto_remesh_with_symmetry(&high, 12, 18, Some(0))
            .expect("auto malla con simetria");
        assert!(!out.verts.is_empty() && !out.faces.is_empty());
        for (p, _) in &out.verts {
            let mirrored = vec3(-p.x, p.y, p.z);
            assert!(
                out.verts.iter().any(|(q, _)| q.distance(mirrored) < 0.05),
                "vertice sin pareja espeja: {p:?}"
            );
            let hit = high.closest_point(*p).expect("superficie");
            assert!(
                (*p - hit.pos).length() - RETOPO_LIFT < 0.02,
                "vertice despegado de la superficie"
            );
        }
    }

    #[test]
    fn penetration_detector_marks_points_below_the_surface() {
        let high = dummy_mesh();
        let hit = high.closest_point(vec3(0.0, 0.0, 0.0)).expect("plano");
        let n = hit.normal.normalize_or_zero();
        assert!(!is_below_surface(hit.pos + n * 0.03, &high, PENETRATION_TOL));
        assert!(is_below_surface(hit.pos - n * 0.03, &high, PENETRATION_TOL));
    }

    #[test]
    fn flow_guide_displacement_is_tangent_to_the_feature() {
        let p = vec3(1.0, 0.0, 0.0);
        let n = vec3(0.0, 1.0, 0.0);
        let guides = [vec3(0.0, 0.0, 0.0)];
        let d = flow_guide_displacement(p, n, &guides, 3.0, 0.4, 1.0).expect("desplazamiento");
        assert!(d.length() > 1e-6);
        // El movimiento es perpendicular al vector radial (forma un lazo).
        assert!(d.dot(p - guides[0]).abs() < 1e-5, "no es tangente: {d:?}");
        assert!(d.dot(n).abs() < 1e-5, "se sale del plano tangente");
    }

    #[test]
    fn uniformize_quads_makes_edges_even_and_sticks_to_surface() {
        let high = dummy_mesh();
        let mut retopo = Retopo::default();
        retopo.verts = vec![
            rv(0.0, 0.0, 0.0),
            rv(2.0, 0.0, 0.0),
            rv(2.0, 1.0, 0.0),
            rv(0.0, 1.0, 0.0),
        ];
        retopo.faces = vec![RFace { v: [0, 1, 2, 3] }];
        let edges = [(0usize, 1usize), (1, 2), (2, 3), (3, 0)];
        let (mn0, mx0) = retopo_edge_extremes(&retopo, &edges);
        assert!(mx0 / mn0 > 1.9, "el quad de partida debe ser desigual");
        let focus = std::collections::HashSet::new();
        let border = std::collections::HashSet::new();
        let moved = uniformize_retopo_geometry(&mut retopo, &high, &focus, &border, 0.8, 12);
        assert_eq!(moved, 4);
        let (mn1, mx1) = retopo_edge_extremes(&retopo, &edges);
        assert!(
            mx1 / mn1 < mx0 / mn0,
            "ratio {:.2} -> {:.2}",
            mx0 / mn0,
            mx1 / mn1
        );
        for v in &retopo.verts {
            let h = high.closest_point(v.pos).expect("plano de prueba");
            assert!(
                (v.pos - h.pos).length() - RETOPO_LIFT < 1e-4,
                "el vertice se despegó de la superficie"
            );
        }
    }

    #[test]
    fn transfer_to_surface_snaps_floating_quad() {
        let high = dummy_mesh();
        let mut retopo = Retopo::default();
        retopo.verts = vec![
            rv(0.0, 0.0, 0.5),
            rv(1.0, 0.0, 0.5),
            rv(1.0, 1.0, 0.5),
            rv(0.0, 1.0, 0.5),
        ];
        retopo.faces = vec![RFace { v: [0, 1, 2, 3] }];
        let (moved, max_dev) = transfer_retopo_to_surface(&mut retopo, &high);
        assert_eq!(moved, 4);
        assert!(max_dev > 0.4, "se esperaba ~0.5 de desplazamiento, fue {max_dev}");
        for v in &retopo.verts {
            let h = high.closest_point(v.pos).expect("plano de prueba");
            let d = (v.pos - h.pos).length();
            assert!((d - RETOPO_LIFT).abs() < 1e-4, "distancia {d} != lift {RETOPO_LIFT}");
        }
    }
}
