# Bitxu S3 Vault & Disk Controller (`bitxu-mod-s3`)

Mòdul plugable oficial de Bitxu (`bitxu-mod-s3`) per connectar **discs durs físics (USB / SATA / NVMe)** i un node d'emmagatzematge d'objectes compatible amb **S3** directament al rack del clúster (`mod-s3`), amb **interfície web de navegació integrada (`/ui`)** i assistent d'onboarding efímer.

> Aquest repositori també serveix com a plantilla modular estàndard (`bitxu-module.json` v1.2, `index.json`, `v1.2.0/bitxu-module.json`, bloc `"mcp"`, Helm chart i onboarding efímer).

## Capacitats principals

- **Servidor MCP (`POST /mcp`) i Auto-Anunci:** exposa `s3_rack_health`, `list_rack_disks`, `list_s3_buckets` i `list_bucket_objects` per JSON-RPC 2.0 i es presenta davant l'Agent Autònom quan rep `BITXU_CONTROLLER_URL`.
- **Controlador de Discs Durs (USB / SATA / NVMe):** detecció automàtica via `lsblk` (`POST /api/disks/scan`), simulació local (`POST /api/disks/virtual`), muntatge (`POST /api/disks/{id}/mount`) i publicació al clúster (`POST /api/disks/{id}/publish`) generant manifests `StorageClass`/`PersistentVolume`, vinculant un bucket S3 directe sobre el disc muntat i registrant-lo al llistat de sistemes de backup de `bitxu-ctl`.
- **Endpoint S3 sobirà:** `PUT|GET|HEAD|DELETE /{bucket}/{key}` i `GET /{bucket}?list-type=2&prefix=...&delimiter=/` amb persistència directa sobre el disc muntat o sobre el PVC `/data` (`filesystem_name: "s3-objects"`).
- **Interfície de navegació i discs (`/ui`):** gestió visual dels discs USB/SATA connectats i explorador interactiu de buckets, carpetes per prefix amb *breadcrumbs*, cerca, pujada/descàrrega/esborrat d'objectes i etiqueta `Zero-Knowledge` per a fitxers `.bitxubak`.
- **Onboarding efímer (`BITXU_MODE=onboarding`):** s'arrenca al port `8081` per definir clau d'accés, secret i bucket per defecte, i envia el webhook `/api/modules/s3/onboarding/complete` per aturar el pod temporal.

## Validació local

```bash
./scripts/validate-module.sh
```
