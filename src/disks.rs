use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiskTransport {
    Usb,
    Sata,
    Nvme,
    Scsi,
    Virtual,
    Other,
}

impl DiskTransport {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Usb => "usb",
            Self::Sata => "sata",
            Self::Nvme => "nvme",
            Self::Scsi => "scsi",
            Self::Virtual => "virtual",
            Self::Other => "other",
        }
    }

    pub fn from_tran(raw: Option<&str>) -> Self {
        match raw.unwrap_or("").trim().to_ascii_lowercase().as_str() {
            "usb" => Self::Usb,
            "sata" | "ata" => Self::Sata,
            "nvme" => Self::Nvme,
            "scsi" | "sas" => Self::Scsi,
            "virtual" => Self::Virtual,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockDisk {
    pub id: String,
    pub device_path: String,
    pub model: String,
    pub serial: Option<String>,
    pub transport: DiskTransport,
    pub size_bytes: u64,
    pub filesystem: Option<String>,
    pub label: Option<String>,
    pub removable: bool,
    pub mounted: bool,
    pub mount_path: Option<String>,
    pub published_bucket: Option<String>,
    pub published_to_cluster: bool,
    pub backup_system_id: Option<String>,
    pub cluster_storage_class: Option<String>,
    pub k8s_storage_manifest: Option<String>,
    pub published_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AttachVirtualDiskRequest {
    #[serde(default)]
    pub id: Option<String>,
    pub model: String,
    #[serde(default = "default_usb")]
    pub transport: DiskTransport,
    #[serde(default = "default_size_gb")]
    pub size_gb: u64,
    #[serde(default = "default_fs")]
    pub filesystem: String,
    #[serde(default)]
    pub label: Option<String>,
}

fn default_usb() -> DiskTransport {
    DiskTransport::Usb
}
fn default_size_gb() -> u64 {
    1000
}
fn default_fs() -> String {
    "ext4".into()
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PublishDiskRequest {
    #[serde(default)]
    pub bucket_name: Option<String>,
    #[serde(default = "default_true")]
    pub share_in_cluster: bool,
    #[serde(default = "default_true")]
    pub register_backup_system: bool,
    #[serde(default)]
    pub controller_url: Option<String>,
    #[serde(default)]
    pub controller_token: Option<String>,
    #[serde(default)]
    pub public_s3_url: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct PersistedDisks {
    disks: BTreeMap<String, BlockDisk>,
}

#[derive(Debug, Clone)]
pub struct DiskController {
    data_dir: PathBuf,
    host_mount_enabled: bool,
    disks: Arc<RwLock<BTreeMap<String, BlockDisk>>>,
}

impl DiskController {
    pub fn load_or_init(data_dir: PathBuf, host_mount_enabled: bool) -> Result<Self, String> {
        fs::create_dir_all(data_dir.join("disks")).map_err(|e| e.to_string())?;
        fs::create_dir_all(data_dir.join("published-manifests")).map_err(|e| e.to_string())?;
        let db_path = data_dir.join(".s3-disks.json");
        let loaded = if db_path.exists() {
            let raw = fs::read_to_string(&db_path).map_err(|e| e.to_string())?;
            serde_json::from_str::<PersistedDisks>(&raw)
                .map(|p| p.disks)
                .unwrap_or_default()
        } else {
            BTreeMap::new()
        };
        Ok(Self {
            data_dir,
            host_mount_enabled,
            disks: Arc::new(RwLock::new(loaded)),
        })
    }

    async fn save(&self) -> Result<(), String> {
        let snap = {
            let g = self.disks.read().await;
            PersistedDisks { disks: g.clone() }
        };
        let bytes = serde_json::to_vec_pretty(&snap).map_err(|e| e.to_string())?;
        let target = self.data_dir.join(".s3-disks.json");
        let tmp = self.data_dir.join(".s3-disks.json.tmp");
        fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &target).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn list_disks(&self) -> Vec<BlockDisk> {
        self.disks.read().await.values().cloned().collect()
    }

    pub async fn active_bucket_mounts(&self) -> BTreeMap<String, PathBuf> {
        let g = self.disks.read().await;
        let mut out = BTreeMap::new();
        for d in g.values() {
            if d.mounted {
                if let (Some(ref bucket), Some(ref mp)) = (&d.published_bucket, &d.mount_path) {
                    out.insert(bucket.clone(), PathBuf::from(mp));
                }
            }
        }
        out
    }

    pub async fn scan_host_disks(&self) -> Vec<BlockDisk> {
        let mut discovered = Vec::new();

        if cfg!(target_os = "linux") {
            if let Ok(out) = Command::new("lsblk")
                .args([
                    "-J",
                    "-b",
                    "-o",
                    "NAME,PATH,MODEL,SERIAL,SIZE,FSTYPE,MOUNTPOINT,TRAN,RM,HOTPLUG,LABEL,TYPE",
                ])
                .output()
            {
                if out.status.success() {
                    if let Ok(val) = serde_json::from_slice::<Value>(&out.stdout) {
                        discovered.extend(parse_lsblk_json(&val));
                    }
                }
            }
        }

        if let Ok(vdir) = env::var("BITXU_VIRTUAL_DISKS_DIR") {
            let p = PathBuf::from(vdir);
            if p.is_dir() {
                if let Ok(rd) = fs::read_dir(&p) {
                    for entry in rd.flatten() {
                        let ep = entry.path();
                        if !ep.is_dir() {
                            continue;
                        }
                        let raw_id = entry.file_name().to_string_lossy().to_string();
                        let id = sanitize_disk_slug(&raw_id);
                        if id.is_empty() {
                            continue;
                        }
                        discovered.push(BlockDisk {
                            id: id.clone(),
                            device_path: ep.display().to_string(),
                            model: format!("Bitxu External USB ({raw_id})"),
                            serial: Some(format!("USB-{id}")),
                            transport: DiskTransport::Usb,
                            size_bytes: 2 * 1024 * 1024 * 1024 * 1024,
                            filesystem: Some("ext4".into()),
                            label: Some(raw_id),
                            removable: true,
                            mounted: false,
                            mount_path: Some(ep.display().to_string()),
                            published_bucket: None,
                            published_to_cluster: false,
                            backup_system_id: None,
                            cluster_storage_class: None,
                            k8s_storage_manifest: None,
                            published_at: None,
                        });
                    }
                }
            }
        }

        let mut g = self.disks.write().await;
        for d in discovered {
            if let Some(prev) = g.get_mut(&d.id) {
                prev.size_bytes = d.size_bytes;
                prev.model = d.model;
                if prev.filesystem.is_none() {
                    prev.filesystem = d.filesystem;
                }
            } else {
                g.insert(d.id.clone(), d);
            }
        }
        let out: Vec<BlockDisk> = g.values().cloned().collect();
        drop(g);
        let _ = self.save().await;
        out
    }

    pub async fn attach_virtual_disk(
        &self,
        req: AttachVirtualDiskRequest,
    ) -> Result<BlockDisk, String> {
        if req.model.trim().is_empty() {
            return Err("Cal indicar el model del disc".into());
        }
        let raw_id = req.id.unwrap_or_else(|| req.model.clone());
        let id = sanitize_disk_slug(&raw_id);
        if id.is_empty() {
            return Err("Identificador de disc invàlid".into());
        }
        let disk_dir = self.data_dir.join("disks").join(&id);
        fs::create_dir_all(&disk_dir).map_err(|e| e.to_string())?;

        let disk = BlockDisk {
            id: id.clone(),
            device_path: format!("virtual://usb/{id}"),
            model: req.model.trim().to_string(),
            serial: Some(format!("BXDISK-{}", id.to_ascii_uppercase())),
            transport: req.transport,
            size_bytes: req.size_gb.max(1) * 1024 * 1024 * 1024,
            filesystem: Some(req.filesystem),
            label: req.label,
            removable: true,
            mounted: false,
            mount_path: Some(disk_dir.display().to_string()),
            published_bucket: None,
            published_to_cluster: false,
            backup_system_id: None,
            cluster_storage_class: None,
            k8s_storage_manifest: None,
            published_at: None,
        };
        let mut g = self.disks.write().await;
        g.insert(id, disk.clone());
        drop(g);
        self.save().await?;
        Ok(disk)
    }

    pub async fn mount_disk(&self, id: &str) -> Result<BlockDisk, String> {
        let mut g = self.disks.write().await;
        let disk = g
            .get_mut(id)
            .ok_or_else(|| format!("Disc '{id}' no trobat"))?;

        let mount_path = if self.host_mount_enabled && disk.device_path.starts_with("/dev/") {
            let p = PathBuf::from("/mnt/bitxu-disks").join(&disk.id);
            fs::create_dir_all(&p).map_err(|e| e.to_string())?;
            if cfg!(target_os = "linux") {
                let status = Command::new("mount")
                    .arg(&disk.device_path)
                    .arg(&p)
                    .status()
                    .map_err(|e| format!("No s'ha pogut executar mount: {e}"))?;
                if !status.success() {
                    return Err(format!("mount ha fallat per '{}'", disk.device_path));
                }
            }
            p
        } else {
            let p = disk
                .mount_path
                .as_ref()
                .map(PathBuf::from)
                .unwrap_or_else(|| self.data_dir.join("disks").join(&disk.id));
            fs::create_dir_all(&p).map_err(|e| e.to_string())?;
            p
        };

        disk.mounted = true;
        disk.mount_path = Some(mount_path.display().to_string());
        let cloned = disk.clone();
        drop(g);
        self.save().await?;
        Ok(cloned)
    }

    pub async fn publish_disk(
        &self,
        id: &str,
        req: &PublishDiskRequest,
        s3_access_key: Option<&str>,
        s3_secret_key: Option<&str>,
        http: &reqwest::Client,
    ) -> Result<(BlockDisk, String, PathBuf, Option<String>), String> {
        let disk = self.mount_disk(id).await?;
        let mount_path = PathBuf::from(
            disk.mount_path
                .clone()
                .ok_or_else(|| "Falta mount_path després de muntar".to_string())?,
        );
        let bucket = req
            .bucket_name
            .as_deref()
            .map(sanitize_disk_slug)
            .filter(|s| s.len() >= 3)
            .unwrap_or_else(|| format!("disk-{}", disk.id));
        fs::create_dir_all(&mount_path).map_err(|e| e.to_string())?;

        let sc_name = format!("bitxu-disk-{}", disk.id);
        let manifest_yaml = if req.share_in_cluster {
            let yaml = render_cluster_storage_yaml(&disk, &sc_name, &mount_path);
            let mpath = self
                .data_dir
                .join("published-manifests")
                .join(format!("{}.yaml", disk.id));
            let _ = fs::write(mpath, &yaml);
            Some(yaml)
        } else {
            None
        };

        let ctl_url = req
            .controller_url
            .clone()
            .or_else(|| env::var("BITXU_CTL_URL").ok())
            .filter(|s| !s.trim().is_empty());
        let ctl_token = req
            .controller_token
            .clone()
            .or_else(|| env::var("BITXU_CTL_TOKEN").ok())
            .filter(|s| !s.trim().is_empty());
        let pub_s3 = req
            .public_s3_url
            .clone()
            .or_else(|| env::var("BITXU_S3_PUBLIC_URL").ok())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "http://bitxu-s3.mod-s3.svc.cluster.local:9000".into());

        let backup_sys_id = format!("rack-s3-{}", disk.id);
        let mut reg_warning = None;
        if req.register_backup_system {
            if let Some(ref ctl) = ctl_url {
                let size_gb = (disk.size_bytes / (1024 * 1024 * 1024)).max(1);
                let friendly = disk.label.clone().unwrap_or_else(|| disk.model.clone());
                let payload = json!({
                    "id": backup_sys_id,
                    "name": format!("Rack {}: {} ({size_gb} GB)", disk.transport.as_str().to_ascii_uppercase(), friendly),
                    "kind": "rack_s3",
                    "scope": "local",
                    "endpoint": pub_s3.trim_end_matches('/'),
                    "bucket": bucket,
                    "prefix": "bitxu",
                    "access_key": s3_access_key,
                    "secret_key": s3_secret_key,
                    "browser_url": format!("{}/ui", pub_s3.trim_end_matches('/')),
                    "disk_meta": {
                        "disk_id": disk.id,
                        "device_path": disk.device_path,
                        "transport": disk.transport.as_str(),
                        "model": disk.model,
                        "capacity_bytes": disk.size_bytes,
                        "shared_cluster_pool": req.share_in_cluster,
                        "cluster_storage_class": if req.share_in_cluster { Some(&sc_name) } else { None },
                    }
                });
                let mut r = http
                    .post(format!("{}/api/backups/systems", ctl.trim_end_matches('/')))
                    .json(&payload);
                if let Some(ref tok) = ctl_token {
                    r = r.bearer_auth(tok);
                }
                match r.send().await {
                    Ok(resp) if resp.status().is_success() => {}
                    Ok(resp) => {
                        reg_warning = Some(format!(
                            "Disc publicat al S3/clúster, però el controlador ha respost HTTP {}",
                            resp.status()
                        ));
                    }
                    Err(e) => {
                        reg_warning = Some(format!(
                            "Disc publicat localment; pendent de sincronitzar amb bitxu-ctl: {e}"
                        ));
                    }
                }
            }
        }

        let updated = {
            let mut g = self.disks.write().await;
            let d = g.get_mut(id).ok_or_else(|| "Disc desaparegut".to_string())?;
            d.published_bucket = Some(bucket.clone());
            d.published_to_cluster = req.share_in_cluster;
            d.backup_system_id = if req.register_backup_system {
                Some(backup_sys_id)
            } else {
                None
            };
            d.cluster_storage_class = if req.share_in_cluster {
                Some(sc_name)
            } else {
                None
            };
            d.k8s_storage_manifest = manifest_yaml;
            d.published_at = Some(Utc::now());
            d.clone()
        };
        self.save().await?;
        Ok((updated, bucket, mount_path, reg_warning))
    }

    pub async fn unmount_disk(
        &self,
        id: &str,
        controller_url: Option<&str>,
        controller_token: Option<&str>,
        http: &reqwest::Client,
    ) -> Result<(BlockDisk, Option<String>), String> {
        let (backup_id, prev_bucket, mount_path, device_path) = {
            let g = self.disks.read().await;
            let d = g.get(id).ok_or_else(|| format!("Disc '{id}' no trobat"))?;
            (
                d.backup_system_id.clone(),
                d.published_bucket.clone(),
                d.mount_path.clone(),
                d.device_path.clone(),
            )
        };

        let ctl = controller_url
            .map(str::to_string)
            .or_else(|| env::var("BITXU_CTL_URL").ok())
            .filter(|s| !s.trim().is_empty());
        let tok = controller_token
            .map(str::to_string)
            .or_else(|| env::var("BITXU_CTL_TOKEN").ok())
            .filter(|s| !s.trim().is_empty());

        if let (Some(ref bid), Some(ref c_url)) = (&backup_id, &ctl) {
            let mut r = http.delete(format!(
                "{}/api/backups/systems/{bid}",
                c_url.trim_end_matches('/')
            ));
            if let Some(ref t) = tok {
                r = r.bearer_auth(t);
            }
            let _ = r.send().await;
        }

        if cfg!(target_os = "linux") && self.host_mount_enabled && device_path.starts_with("/dev/") {
            if let Some(ref mp) = mount_path {
                let _ = Command::new("umount").arg(mp).status();
            }
        }

        let mut g = self.disks.write().await;
        let d = g.get_mut(id).ok_or_else(|| "Disc no trobat".to_string())?;
        d.mounted = false;
        d.published_bucket = None;
        d.published_to_cluster = false;
        d.backup_system_id = None;
        d.cluster_storage_class = None;
        let out = d.clone();
        drop(g);
        self.save().await?;
        Ok((out, prev_bucket))
    }
}

pub fn parse_lsblk_json(root: &Value) -> Vec<BlockDisk> {
    let mut out = Vec::new();
    let Some(devs) = root.get("blockdevices").and_then(Value::as_array) else {
        return out;
    };
    collect_lsblk_recursive(devs, None, &mut out);
    out
}

fn collect_lsblk_recursive(nodes: &[Value], parent_tran: Option<&str>, out: &mut Vec<BlockDisk>) {
    for node in nodes {
        let name = node.get("name").and_then(Value::as_str).unwrap_or("");
        let path = node
            .get("path")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("/dev/{name}"));
        let dev_type = node.get("type").and_then(Value::as_str).unwrap_or("");
        let mp = node.get("mountpoint").and_then(Value::as_str);
        let tran = node.get("tran").and_then(Value::as_str).or(parent_tran);
        let children = node.get("children").and_then(Value::as_array);

        if dev_type == "loop" || dev_type == "rom" || matches!(mp, Some("/") | Some("/boot") | Some("/boot/efi") | Some("[SWAP]")) {
            continue;
        }
        // If parent disk has partitions as children, skip raw parent disk unless no children exist
        if let Some(ch) = children {
            if !ch.is_empty() {
                let has_system_mount = ch.iter().any(|c| {
                    matches!(
                        c.get("mountpoint").and_then(Value::as_str),
                        Some("/") | Some("/boot") | Some("/boot/efi")
                    )
                });
                if has_system_mount {
                    continue;
                }
                collect_lsblk_recursive(ch, tran, out);
                continue;
            }
        }

        let rm = node.get("rm").and_then(|v| {
            v.as_bool()
                .or_else(|| v.as_u64().map(|n| n != 0))
                .or_else(|| v.as_str().map(|s| s == "1" || s == "true"))
        }).unwrap_or(false);
        let hotplug = node.get("hotplug").and_then(|v| {
            v.as_bool()
                .or_else(|| v.as_u64().map(|n| n != 0))
        }).unwrap_or(false);

        let transport = DiskTransport::from_tran(tran);
        let include = rm || hotplug || matches!(transport, DiskTransport::Usb | DiskTransport::Sata | DiskTransport::Nvme | DiskTransport::Scsi);
        if !include || name.is_empty() {
            continue;
        }

        let size_bytes = node
            .get("size")
            .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
            .unwrap_or(0);
        if size_bytes == 0 {
            continue;
        }

        out.push(BlockDisk {
            id: sanitize_disk_slug(name),
            device_path: path,
            model: node
                .get("model")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(name)
                .to_string(),
            serial: node.get("serial").and_then(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            transport,
            size_bytes,
            filesystem: node.get("fstype").and_then(Value::as_str).map(str::to_string).filter(|s| !s.is_empty()),
            label: node.get("label").and_then(Value::as_str).map(str::to_string).filter(|s| !s.is_empty()),
            removable: rm || hotplug,
            mounted: mp.is_some(),
            mount_path: mp.map(str::to_string),
            published_bucket: None,
            published_to_cluster: false,
            backup_system_id: None,
            cluster_storage_class: None,
            k8s_storage_manifest: None,
            published_at: None,
        });
    }
}

fn sanitize_disk_slug(raw: &str) -> String {
    let mut out = String::new();
    for c in raw.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if (c == '-' || c == '_' || c == ' ' || c == '.') && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= 36 {
            break;
        }
    }
    out.trim_matches('-').to_string()
}

fn render_cluster_storage_yaml(
    disk: &BlockDisk,
    sc_name: &str,
    mount_path: &std::path::Path,
) -> String {
    let gb = (disk.size_bytes / (1024 * 1024 * 1024)).max(1);
    format!(
        r#"# Generated by bitxu-mod-s3 Disk Controller for cluster-wide sharing
apiVersion: storage.k8s.io/v1
kind: StorageClass
metadata:
  name: {sc_name}
  labels:
    bitxu.com/disk-controller: "true"
    bitxu.com/transport: "{transport}"
provisioner: driver.longhorn.io
reclaimPolicy: Retain
volumeBindingMode: WaitForFirstConsumer
parameters:
  numberOfReplicas: "2"
  staleReplicaTimeout: "30"
  diskSelector: "{sc_name}"
---
apiVersion: v1
kind: PersistentVolume
metadata:
  name: pv-{sc_name}
  labels:
    bitxu.com/disk-id: "{disk_id}"
    bitxu.com/transport: "{transport}"
    bitxu.com/s3-bucket: "disk-{disk_id}"
spec:
  capacity:
    storage: {gb}Gi
  accessModes:
    - ReadWriteOnce
    - ReadWriteMany
  persistentVolumeReclaimPolicy: Retain
  storageClassName: {sc_name}
  hostPath:
    path: "{mount_path}"
"#,
        transport = disk.transport.as_str(),
        disk_id = disk.id,
        mount_path = mount_path.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lsblk_and_skips_root_system_disk() {
        let sample = json!({
            "blockdevices": [
                {
                    "name": "mmcblk0",
                    "path": "/dev/mmcblk0",
                    "model": "SDCard",
                    "size": 64000000000u64,
                    "tran": null,
                    "rm": false,
                    "type": "disk",
                    "children": [
                        { "name": "mmcblk0p1", "path": "/dev/mmcblk0p1", "size": 500000000u64, "mountpoint": "/boot", "type": "part" },
                        { "name": "mmcblk0p2", "path": "/dev/mmcblk0p2", "size": 63000000000u64, "mountpoint": "/", "type": "part" }
                    ]
                },
                {
                    "name": "sda",
                    "path": "/dev/sda",
                    "model": "Samsung Portable SSD T7",
                    "serial": "S12345",
                    "size": 4000000000000u64,
                    "tran": "usb",
                    "rm": true,
                    "hotplug": true,
                    "type": "disk",
                    "children": [
                        { "name": "sda1", "path": "/dev/sda1", "size": 4000000000000u64, "fstype": "ext4", "label": "FotosCasa", "type": "part" }
                    ]
                }
            ]
        });
        let disks = parse_lsblk_json(&sample);
        assert_eq!(disks.len(), 1);
        assert_eq!(disks[0].id, "sda1");
        assert_eq!(disks[0].transport, DiskTransport::Usb);
        assert_eq!(disks[0].label.as_deref(), Some("FotosCasa"));
    }
}
