# rept 1

Herramienta de retopología *clean-room* escrita en Rust con macroquad.
Versión **1.8.1**.

Quads pegados a la superficie, aristas rectas, simetría, trazado libre con
lápiz y parche de rejilla. Carga mallas de hasta **6 millones de triángulos**
manteniendo la interacción fluida.

La 1.8.1 corrige el parche pequeño o denso: ahora crea todas sus caras y no
deja puntos sueltos.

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

## Modelos grandes

- Límite actual: ~6.000.000 de triángulos y 8.000.000 de vértices.
- La malla base se construye una sola vez al cargar; editar la retopología no
  vuelve a copiar millones de vértices a la GPU.
- Medición rápida de carga y drawcalls:

```powershell
.\target\release\rept-1.exe --bench ruta\modelo.ply
```

## Controles

- Botón derecho: orbitar. Rueda: zoom. Botón central / Shift: desplazar.
- **1** Mover, **2** Dibujar, **T** Triángulo, **3** Borrar, **4** Elegir,
  **5** Relajar, **6** Rellenar, **7** Loop, **P** Trazar, **N** Parche.
- **Dibujar**: 4 clics por quad. El punto se imanta al vértice más cercano y
  el clic lo reutiliza para unir la malla.
- **Trazar**: dibuja con el lápiz sobre el modelo y pulsa *Ejecutar trazado*.
- **Parche**: dibuja un lazo cerrado sobre el modelo; aparece una rejilla con
  filas/columnas ajustables. Las flechas cambian filas y columnas, arrastra las
  esquinas ámbar y pulsa **Enter** para confirmar.
- **Ctrl+Z / Ctrl+Y**: deshacer / rehacer. **G**: rejilla.
- **S**: simetría en X.

## Exportar

Menú **Archivo → Exportar** (OBJ, PLY, STL, OFF, GLB).

## Pruebas

```powershell
cargo test
.\target\debug\rept-1.exe --open modelos\estudio_cabeza.obj --self-test salida.json
```
