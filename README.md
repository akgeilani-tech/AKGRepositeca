# AKG Repositeca

<img src="docs/images/repositecaBannerV1.jpeg" alt="AKG Repositeca" width="100%" />

Gestor local de repositorios GitHub para Linux x86_64. Guarda una instantánea
ZIP de cada repositorio, extrae el README y los medios que este necesita, y
mantiene un `metadata.json` portable en cada carpeta. Admite **varias
bibliotecas autocontenidas**: cada una lleva su propia base de datos y sus logs.

- **Autor:** Ahmed Geilani
- **Repositorio:** https://github.com/akgeilani-tech/AKGRepositeca
- **Licencia:** MIT
- **Stack:** Rust + Tauri v2 + SQLite + HTML/CSS/JS

## Funciones

- Varias bibliotecas autocontenidas: abrir, crear y cerrar desde Configuración.
- Biblioteca local con autores, etiquetas, favoritos, búsqueda y filtros.
- Alta por URL de GitHub con autocompletado de metadatos y README.
- Descarga de instantáneas ZIP por repositorio.
- Extracción del README y de las imágenes/videos locales referenciados.
- Visor de README con vista previa y Markdown original.
- Sincronización manual y comprobación de actualizaciones.
- Demonio diario opcional mediante timer de usuario systemd.
- Notificaciones de escritorio con acciones.
- Eliminación de repositorios con opción explícita de borrar del disco.
- Exportación ZIP en modos `full`, `clean` y `docs`.
- Token de GitHub opcional guardado en el llavero del sistema.
- Interfaz offline, sin CDN.

### Galería

<table>
  <tr>
    <td width="50%"><img src="docs/images/screen1.png" alt="Captura de pantalla 1" width="100%" /></td>
    <td width="50%"><img src="docs/images/screen2.png" alt="Captura de pantalla 2" width="100%" /></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/screen3.png" alt="Captura de pantalla 3" width="100%" /></td>
    <td width="50%"><img src="docs/images/screen4.png" alt="Captura de pantalla 4" width="100%" /></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/screen5.png" alt="Captura de pantalla 5" width="100%" /></td>
    <td width="50%"></td>
  </tr>
</table>

## Estructura de la biblioteca

```text
<Biblioteca>/
├── repositeca.db
├── logs/repositeca.log
└── <owner>/<repo>/
    ├── README.md
    ├── metadata.json
    ├── <repo>.zip
    └── <medios locales referenciados por README>
```

La ruta de la biblioteca abierta se recuerda en
`~/.config/com.akgeilani.repositeca/active-library`. Cada carpeta es gestionada
por la app. El README se muestra en la interfaz, pero no se edita desde ella en
v1. El campo `description` de `metadata.json` es el “About” del repositorio.

## Requisitos

- Linux x86_64 (64 bits).
- WebKitGTK 4.1, GTK3 y libsoup3 en runtime.
- Rust/Cargo para compilar.
- Tauri CLI v2.
- Para `.deb`/`.rpm`/AppImage: ver `tools/docker/Dockerfile`.

## Compilación con Docker (recomendada en este entorno)

```sh
./scripts/docker-build.sh
```

Genera el binario y los paquetes en:

```text
src-tauri/target/x86_64-unknown-linux-gnu/release/
src-tauri/target/x86_64-unknown-linux-gnu/release/bundle/
```

## Compilación en el host

Instala las dependencias de desarrollo de la sección 2.16 del documento de
creación y ejecuta:

```sh
cargo install tauri-cli --version "^2" --locked
./scripts/build-css.sh
./scripts/build.sh
```

## Ejecución

```sh
./src-tauri/target/x86_64-unknown-linux-gnu/release/akg-repositeca
```

o, en desarrollo:

```sh
./scripts/dev.sh
```

## Demonio diario

En **Configuración**, activa “Iniciar demonio de sincronización al iniciar
sesión”. La app instala:

- `~/.local/bin/akg-repositeca` (wrapper estable)
- `~/.config/systemd/user/akg-repositeca-sync.service`
- `~/.config/systemd/user/akg-repositeca-sync.timer`

El timer usa `Persistent=true` y se ejecuta una vez al día a la hora
configurada. Si el equipo estuvo apagado, se ejecuta en el siguiente inicio de
sesión. El demonio no está disponible dentro de Flatpak.

## Paquetes

- `.deb` y `.rpm` con integración completa.
- AppImage portable.
- Flatpak: `./scripts/build-flatpak.sh` (requiere runtime/SDK de GNOME y
  `flatpak-builder`). El demonio systemd se desactiva dentro del sandbox.

## Seguridad

- El token nunca se escribe en SQLite, `metadata.json`, ZIP ni logs.
- El README se sanitiza con DOMPurify y una CSP estricta.
- Las rutas se validan para evitar escapes y borrados fuera de la biblioteca.
- Los ZIP se validan contra rutas inseguras, symlinks y límites de tamaño.
- La app no ejecuta hooks, scripts ni binarios de los repositorios.

## Limitaciones

- No hay historial Git local: el ZIP es una instantánea.
- Los medios externos no se descargan; si no hay red, no se muestran.
- Los iframes de YouTube/Vimeo se muestran como enlace, no embebidos.
- La reproducción de video depende de los códecs disponibles en WebKitGTK.
- La sincronización diaria requiere systemd de usuario.
- Flatpak no puede instalar el demonio systemd.
- Solo para Linux.

## Licencia

MIT. Consulta `LICENSE` y `THIRD_PARTY_NOTICES.md`.
