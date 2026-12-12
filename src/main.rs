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
        // Cada quad pegado añade 384 vertices e indices. La capacidad por
        // defecto (10000/5000) recortaba la geometria y macroquad avisaba
        // "geometry() exceeded max drawcall size, clamping".
        draw_call_vertex_capacity: 60_000,
        draw_call_index_capacity: 60_000,
        ..Default::default()
    }
}

struct Cli {
    open: Option<PathBuf>,
    project: Option<PathBuf>,
    screenshot: Option<PathBuf>,
    self_test: Option<PathBuf>,
    associate: bool,
}

fn parse_args() -> Result<Cli, String> {
    let mut cli = Cli {
        open: None,
        project: None,
        screenshot: None,
        self_test: None,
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
                     --self-test   ejecuta la prueba automatica, escribe el JSON y sale"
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
