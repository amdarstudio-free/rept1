//! rept 1 entry point: window setup, command line handling and main loop.

mod app;
mod icon;
mod mesh;
mod ui;

use macroquad::miniquad::conf::Icon;
use macroquad::prelude::*;
use std::path::PathBuf;

fn window_conf() -> macroquad::conf::Conf {
    macroquad::conf::Conf {
        miniquad_conf: Conf {
            icon: Some(Icon {
                small: icon::SMALL,
                medium: icon::MEDIUM,
                big: icon::BIG,
            }),
            window_title: concat!(
                "rept 1 v",
                env!("CARGO_PKG_VERSION"),
                " - estudio de retopologia"
            )
            .to_owned(),
            window_width: 1440,
            window_height: 900,
            high_dpi: false,
            window_resizable: true,
            sample_count: 4,
            ..Default::default()
        },
        // Cada drawcall admite hasta 64 000 vértices (índice u16) y 230 000
        // índices. Así un modelo de millones de triángulos se dibuja con unas
        // pocas decenas de llamadas en vez de miles.
        draw_call_vertex_capacity: 65_000,
        draw_call_index_capacity: 240_000,
        ..Default::default()
    }
}

struct Cli {
    open: Option<PathBuf>,
    project: Option<PathBuf>,
    screenshot: Option<PathBuf>,
    self_test: Option<PathBuf>,
    bench: Option<PathBuf>,
    associate: bool,
}

fn parse_args() -> Result<Cli, String> {
    let mut cli = Cli {
        open: None,
        project: None,
        screenshot: None,
        self_test: None,
        bench: None,
        associate: false,
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--open" | "-o" => {
                let value = args.get(i + 1).ok_or("--open necesita una ruta")?;
                cli.open = Some(PathBuf::from(value));
                i += 2;
            }
            "--screenshot" => {
                let value = args.get(i + 1).ok_or("--screenshot necesita una ruta PNG")?;
                cli.screenshot = Some(PathBuf::from(value));
                i += 2;
            }
            "--project" => {
                let value = args.get(i + 1).ok_or("--project necesita una ruta")?;
                cli.project = Some(PathBuf::from(value));
                i += 2;
            }
            "--associate" => {
                cli.associate = true;
                i += 1;
            }
            "--self-test" => {
                let value = args
                    .get(i + 1)
                    .ok_or("--self-test necesita una ruta JSON")?;
                cli.self_test = Some(PathBuf::from(value));
                i += 2;
            }
            "--bench" => {
                let value = args
                    .get(i + 1)
                    .ok_or("--bench necesita una ruta de modelo")?;
                cli.bench = Some(PathBuf::from(value));
                i += 2;
            }
            "--help" | "-h" => {
                println!(
                    "rept 1\n\
                     Uso: rept 1 [--open modelo.obj|.ply|.fbx] [--project proyecto.rept1]\n\
                     [--screenshot captura.png] [--self-test prueba.json] [--associate]\n\
                     \n\
                     --open        abre un modelo OBJ, PLY o FBX al arrancar\n\
                     --project     abre un proyecto .rept1 al arrancar\n\
                     --associate  registra .rept1 en Windows y sale\n\
                     --screenshot  dibuja 120 fotogramas, guarda un PNG y sale\n\
                     --self-test   ejecuta la prueba automatica, escribe el JSON y sale\n\
                     --bench       mide la carga y el render de un modelo y sale"
                );
                std::process::exit(0);
            }
            other => {
                if other.starts_with('-') {
                    return Err(format!("argumento desconocido: {other}"));
                }
                // Doble clic de Windows / arrastrar un archivo: los
                // proyectos .rept1 (o los antiguos .rept1.json) se abren
                // como proyecto y el resto como malla de referencia.
                let path = PathBuf::from(other);
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                if ext == "rept1" || ext == "json" {
                    cli.project = Some(path);
                } else {
                    cli.open = Some(path);
                }
                i += 1;
            }
        }
    }
    Ok(cli)
}

fn run_bench(path: &std::path::Path) {
    use std::time::Instant;

    let started = Instant::now();
    let mesh = match mesh::load_file(path) {
        Ok(mesh) => mesh,
        Err(err) => {
            eprintln!("rept 1 bench: {err}");
            std::process::exit(1);
        }
    };
    let load = started.elapsed();

    let started = Instant::now();
    let render = mesh.build_render_meshes(vec3(0.0, 0.0, 3.0));
    let render_build = started.elapsed();

    let mut render_vertices = 0usize;
    let mut render_tris = 0usize;
    for m in &render {
        render_vertices += m.vertices.len();
        render_tris += m.indices.len() / 3;
    }

    let started = Instant::now();
    let mut hits = 0usize;
    for i in 0..256 {
        let t = i as f32 / 256.0;
        let p = vec3(t * 2.0 - 1.0, (t * 7.0).sin() * 0.4, (t * 13.0).cos() * 0.4);
        if mesh.closest_point(p).is_some() {
            hits += 1;
        }
    }
    let queries = started.elapsed();

    // Puntos sobre la superficie (el caso real de pegado de la retopo).
    let started = Instant::now();
    let step = (mesh.positions.len() / 256).max(1);
    let mut surface_hits = 0usize;
    for i in (0..mesh.positions.len()).step_by(step).take(256) {
        let p = mesh.positions[i];
        if mesh.closest_point(p).is_some() {
            surface_hits += 1;
        }
    }
    let surface_queries = started.elapsed();

    let started = Instant::now();
    let mut rays = 0usize;
    let eye = vec3(0.0, 0.0, 3.0);
    for i in 0..256 {
        let t = i as f32 / 256.0;
        let p = vec3((t * 2.0 - 1.0) * 0.8, ((t * 7.0).sin() * 0.4) * 0.8, 0.0);
        if mesh.raycast(eye, (p - eye).normalize_or_zero()).is_some() {
            rays += 1;
        }
    }
    let ray_queries = started.elapsed();

    println!("rept 1 bench: {}", path.display());
    println!(
        "  malla: {} vertices, {} triangulos",
        mesh.vertex_count(),
        mesh.tri_count()
    );
    println!("  carga (parseo + normales + BVH): {:.3} s", load.as_secs_f64());
    println!(
        "  render: {} drawcalls, {} vertices, {} triangulos, construir {:.3} s",
        render.len(),
        render_vertices,
        render_tris,
        render_build.as_secs_f64()
    );
    println!(
        "  closest_point x256: {:.3} ms ({} impactos)",
        queries.as_secs_f64() * 1000.0,
        hits
    );
    println!(
        "  closest_point superficie x256: {:.3} ms ({} impactos)",
        surface_queries.as_secs_f64() * 1000.0,
        surface_hits
    );
    println!(
        "  raycast x256: {:.3} ms ({} impactos)",
        ray_queries.as_secs_f64() * 1000.0,
        rays
    );
}

#[macroquad::main(window_conf)]
async fn main() {
    let cli = match parse_args() {
        Ok(cli) => cli,
        Err(err) => {
            eprintln!("rept 1: {err}");
            eprintln!("Usa --help para ver las opciones.");
            std::process::exit(2);
        }
    };

    if cli.associate {
        match app::associate_project() {
            Ok(()) => println!("rept 1: .rept1 asociado con rept 1"),
            Err(e) => eprintln!("rept 1: no se pudo asociar: {e}"),
        }
        std::process::exit(0);
    }

    if let Some(path) = cli.bench.as_deref() {
        run_bench(path);
        std::process::exit(0);
    }

    let mut app = app::App::new(cli.open, cli.screenshot, cli.self_test);
    if let Some(p) = cli.project.as_deref() {
        app.open_project_from(p);
    }

    loop {
        let input = app.next_input();
        app.update(&input);
        app.draw(&input);
        app.after_frame();

        if app.should_quit() {
            break;
        }

        next_frame().await;
    }

    // Si salimos con el cursor oculto (vista 3D), devolverlo al sistema.
    macroquad::miniquad::window::show_mouse(true);
}
