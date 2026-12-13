# Changelog - Bitxu S3 Vault (`bitxu-mod-s3`)

## [1.0.0] - 2026-12-13
- Emmagatzematge d'objectes compatible amb S3 (`PUT`, `GET`, `HEAD`, `DELETE`, `ListObjectsV2` XML/JSON) sobre el volum sobirà del rack Bitxu.
- Interfície web de navegació (`/ui`) sense dependències externes per explorar buckets, carpetes per prefix, fitxers `.bitxubak`, pujades, descàrregues i esborrats.
- Assistent d'onboarding efímer (`BITXU_MODE=onboarding` a port `8081`) per configurar claus d'accés i bucket per defecte.
