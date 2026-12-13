# Bitxu S3 Vault (`bitxu-mod-s3`)

Mòdul plugable oficial de Bitxu (`bitxu-mod-s3`) per connectar un node d'emmagatzematge d'objectes compatible amb **S3** directament al rack del clúster (`mod-s3`), amb **interfície web de navegació integrada (`/ui`)** i assistent d'onboarding efímer.

> Aquest repositori també serveix com a plantilla modular estàndard (`bitxu-module.json` v1.2, `index.json`, `v1.0.0/bitxu-module.json`, Helm chart i onboarding efímer).

## Capacitats principals

- **Endpoint S3 sobirà**: `PUT|GET|HEAD|DELETE /{bucket}/{key}` i `GET /{bucket}?list-type=2&prefix=...&delimiter=/` amb persistència atòmica sobre el PVC `/data` (`filesystem_name: "s3-objects"`).
- **Interfície de navegació web (`/ui`)**: explorador interactiu de buckets, carpetes per prefix amb breadcrumbs, cerca, pujada/descàrrega/esborrat d'objectes i indicador visual per a còpies xifrades `.bitxubak`.
- **Autodetectat per `bitxu-ctl`**: quan instal·les `bitxu-mod-s3` al teu rack, `bitxu-ctl` el registra automàticament com a destí de backup `"rack-s3"` sense configuració manual.
- **Onboarding efímer (`BITXU_MODE=onboarding`)**: s'arrenca al port `8081` per definir clau d'accés, secret i bucket per defecte, i envia el webhook `/api/modules/s3/onboarding/complete` per aturar el pod temporal.

## Validació local

```bash
./scripts/validate-module.sh
```
