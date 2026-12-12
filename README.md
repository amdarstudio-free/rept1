# rept 1

Herramienta de retopología *clean-room* escrita en Rust con macroquad.
Versión **1.6.3**.

Quads pegados a la superficie, aristas rectas, simetría y trazado libre con
lápiz.

## Compilar y ejecutar

```powershell
cargo build --release
.\target\release\rept-1.exe
```

Abrir un modelo al arrancar:

```powershell
.\target\release\rept-1.exe --open modelos\estudio_cabeza.obj
```

Modelos de prueba incluidos en `modelos/`.

## Controles

- Botón derecho: orbitar. Rueda: zoom. Botón central / Shift: desplazar.
- **1** Mover, **2** Dibujar, **T** Triángulo, **3** Borrar, **4** Elegir,
  **5** Relajar, **P** Trazar.
- **Dibujar**: 4 clics por quad. El punto se imanta al vértice más cercano y
  el clic lo reutiliza para unir la malla.
- **Trazar**: dibuja con el lápiz sobre el modelo y pulsa *Ejecutar trazado*.
- **Ctrl+Z / Ctrl+Y**: deshacer / rehacer. **G**: rejilla.
- **S**: simetría en X.

## Exportar

Menú **Archivo → Exportar** (OBJ, PLY, STL, OFF, GLB).

## Pruebas

```powershell
cargo test
.\target\debug\rept-1.exe --open modelos\estudio_cabeza.obj --self-test salida.json
```
