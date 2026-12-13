# Changelog - Bitxu S3 Vault (`bitxu-mod-s3`)

## [1.1.0] - 2026-12-13
- **Controlador de Discs Durs (USB / SATA / NVMe):** detecció (`lsblk`), muntatge i publicació de discs externs com a `StorageClass`/`PersistentVolume` compartits al clúster i com a buckets S3 directes sobre el disc.
- **Autoregistre al Registre de Sistemes de Backup:** en publicar un disc (`POST /api/disks/{id}/publish`), es registra automàticament a `bitxu-ctl` com a sistema de backup local seleccionable.
- Nova secció interactiva de gestió de discs dins `/ui` i opció Helm `disks.hostPassThrough`.

## [1.0.0] - 2026-12-13
- Emmagatzematge d'objectes compatible amb S3 (`PUT`, `GET`, `HEAD`, `DELETE`, `ListObjectsV2` XML/JSON) sobre el volum sobirà del rack Bitxu.
- Interfície web de navegació (`/ui`) sense dependències externes per explorar buckets, carpetes per prefix, fitxers `.bitxubak`, pujades, descàrregues i esborrats.
- Assistent d'onboarding efímer (`BITXU_MODE=onboarding` a port `8081`) per configurar claus d'accés i bucket per defecte.
