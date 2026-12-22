//! The command of every operation: its name, what it does to what exists, and the fields typed without a flag.
//! A new operation in the API has no command until it has a row here (a test names it). Before adding one, read its
//! request's comments for a value that replaces or clears when left out: that goes in `guard.rs`.

use cli_engine::Tier;

/// The command of one operation.
#[derive(Debug, Clone, Copy)]
pub struct Op {
    /// `Service/Method`.
    pub rpc: &'static str,
    /// The command path, words separated by spaces.
    pub command: &'static str,
    pub tier: Tier,
    /// Request fields given as arguments, in order.
    pub args: &'static [&'static str],
}

const fn read(rpc: &'static str, command: &'static str, args: &'static [&'static str]) -> Op {
    Op {
        rpc,
        command,
        tier: Tier::Read,
        args,
    }
}

const fn change(rpc: &'static str, command: &'static str, args: &'static [&'static str]) -> Op {
    Op {
        rpc,
        command,
        tier: Tier::Mutate,
        args,
    }
}

/// Deletes or overwrites data, or takes a running thing away: it needs `--yes` or an answer at the terminal.
const fn destroy(rpc: &'static str, command: &'static str, args: &'static [&'static str]) -> Op {
    Op {
        rpc,
        command,
        tier: Tier::Destructive,
        args,
    }
}

const SERVER: &[&str] = &["server_id"];
const IPV4: &[&str] = &["ipv4_address_id"];
const IMAGE: &[&str] = &["custom_operating_system_id"];
const NETWORK: &[&str] = &["private_network_id"];
const NETWORK_SERVER: &[&str] = &["private_network_id", "server_id"];
const FILE_SYSTEM: &[&str] = &["file_system_id"];
const BALANCER: &[&str] = &["load_balancer_id"];
const KEY: &[&str] = &["key_id"];
const WORKSPACE: &[&str] = &["workspace_id"];
const NAME: &[&str] = &["name"];
const NONE: &[&str] = &[];

#[rustfmt::skip]
pub const OPS: &[Op] = &[
    read("ServerService/ListServers", "server list", NONE),
    read("ServerService/GetServer", "server get", SERVER),
    change("ServerService/CreateServer", "server create", NAME),
    destroy("ServerService/DeleteServer", "server delete", SERVER),
    change("ServerService/StartServer", "server start", SERVER),
    change("ServerService/StopServer", "server stop", SERVER),
    change("ServerService/RebootServer", "server restart", SERVER),
    change("ServerService/ResizeServer", "server resize", SERVER),
    change("ServerService/ChangeServerSeries", "server change-series", SERVER),
    change("ServerService/SetServerIpv6ReverseDns", "server reverse-dns", &["server_id", "reverse_dns"]),
    read("ServerService/QuoteServer", "server quote", NONE),
    read("ServerService/QuoteServerCommitment", "server quote-commitment", NONE),
    read("ServerService/QuoteServerResize", "server quote-resize", SERVER),
    read("ServerService/QuoteServerResizeLimit", "server quote-resize-limit", SERVER),
    read("ServerService/QuoteServerSeriesChange", "server quote-series-change", SERVER),
    read("ServerService/GetServerPricing", "server pricing", NONE),
    read("ServerService/GetServerTraffic", "server traffic", SERVER),
    read("ServerService/GetServerFirewall", "server firewall get", SERVER),
    change("ServerService/ReplaceServerFirewall", "server firewall replace", SERVER),
    change("ServerService/RequestServerMailPorts", "server mail-ports request", SERVER),
    change("ServerService/EnrollServerDiskBackups", "server backup enroll", SERVER),
    destroy("ServerService/UnenrollServerDiskBackups", "server backup unenroll", SERVER),
    read("ServerService/ListServerDiskBackups", "server backup list", SERVER),
    change("ServerService/CreateServerDiskBackup", "server backup create", SERVER),
    destroy("ServerService/DeleteServerDiskBackup", "server backup delete", &["server_id", "disk_backup_id"]),
    destroy("ServerService/RestoreServerDisk", "server backup restore", &["server_id", "disk_backup_id"]),
    change("ServerService/AttachInstallMedia", "server media attach", &["server_id", "install_media_id"]),
    change("ServerService/DetachInstallMedia", "server media detach", &["server_id", "install_media_id"]),
    change("ServerService/EnableRescue", "server rescue enable", SERVER),
    change("ServerService/DisableRescue", "server rescue disable", SERVER),
    change("ServerService/EnableServerBmc", "server bmc enable", SERVER),
    change("ServerService/RotateServerBmcCredential", "server bmc rotate", SERVER),
    change("ServerService/DisableServerBmc", "server bmc disable", SERVER),
    read("ServerService/GetCommitmentOrder", "commitment-order get", &["order_id"]),
    read("ServerService/ListOperatingSystems", "os list", NONE),
    read("ServerService/ListServerLocations", "location list", NONE),
    read("ServerService/ListSshKeys", "ssh-key list", NONE),
    change("ServerService/CreateSshKey", "ssh-key create", NAME),
    destroy("ServerService/DeleteSshKey", "ssh-key delete", &["ssh_key_id"]),
    read("ServerService/ListIpv4Addresses", "ipv4 list", NONE),
    read("ServerService/GetIpv4Address", "ipv4 get", IPV4),
    change("ServerService/CreateIpv4Address", "ipv4 create", &["location"]),
    destroy("ServerService/DeleteIpv4Address", "ipv4 delete", IPV4),
    change("ServerService/AttachIpv4Address", "ipv4 attach", &["ipv4_address_id", "server_id"]),
    change("ServerService/DetachIpv4Address", "ipv4 detach", IPV4),
    change("ServerService/SetIpv4AddressReverseDns", "ipv4 reverse-dns", &["ipv4_address_id", "reverse_dns"]),
    change("ServerService/CreateCustomOperatingSystem", "custom-os create", NAME),
    read("ServerService/GetCustomOperatingSystem", "custom-os get", IMAGE),
    read("ServerService/ListCustomOperatingSystems", "custom-os list", NONE),
    change("ServerService/UpdateCustomOperatingSystem", "custom-os update", IMAGE),
    destroy("ServerService/DeleteCustomOperatingSystem", "custom-os delete", IMAGE),
    change("ServerService/CreatePrivateNetwork", "private-network create", NAME),
    read("ServerService/GetPrivateNetwork", "private-network get", NETWORK),
    read("ServerService/ListPrivateNetworks", "private-network list", NONE),
    change("ServerService/UpdatePrivateNetwork", "private-network update", NETWORK),
    destroy("ServerService/DeletePrivateNetwork", "private-network delete", NETWORK),
    change("ServerService/AttachServerToPrivateNetwork", "private-network attach", NETWORK_SERVER),
    change("ServerService/UpdatePrivateNetworkAttachment", "private-network update-attachment", NETWORK_SERVER),
    change("ServerService/DetachServerFromPrivateNetwork", "private-network detach", NETWORK_SERVER),

    read("FileSystemService/QuoteFileSystem", "file-system quote", NONE),
    // It turns on the expiry of the bucket's old object versions.
    destroy("FileSystemService/CreateFileSystem", "file-system create", NAME),
    read("FileSystemService/GetFileSystem", "file-system get", FILE_SYSTEM),
    read("FileSystemService/ListFileSystems", "file-system list", NONE),
    change("FileSystemService/ResizeFileSystem", "file-system resize", FILE_SYSTEM),
    destroy("FileSystemService/DeleteFileSystem", "file-system delete", FILE_SYSTEM),
    change("FileSystemService/ResyncFileSystem", "file-system resync", FILE_SYSTEM),
    change("FileSystemService/AttachMount", "file-system mount attach", &["file_system_id", "server_id"]),
    change("FileSystemService/DetachMount", "file-system mount detach", &["mount_id"]),
    read("FileSystemService/ListMounts", "file-system mount list", NONE),

    change("LoadBalancerService/CreateLoadBalancer", "load-balancer create", NAME),
    read("LoadBalancerService/GetLoadBalancer", "load-balancer get", BALANCER),
    read("LoadBalancerService/ListLoadBalancers", "load-balancer list", NONE),
    change("LoadBalancerService/UpdateLoadBalancer", "load-balancer update", BALANCER),
    destroy("LoadBalancerService/DeleteLoadBalancer", "load-balancer delete", BALANCER),
    read("LoadBalancerService/GetLoadBalancerPricing", "load-balancer pricing", NONE),

    read("StorageService/GetStorageOverview", "storage overview", NONE),
    read("StorageService/GetStorageUsageSeries", "storage usage", &["month"]),
    read("StorageService/GetStorageAvailability", "storage availability", NONE),
    destroy("StorageService/DeleteStorage", "storage delete", NONE),
    read("StorageService/QuoteDedicatedHive", "storage hive quote", NONE),
    change("StorageService/CreateDedicatedHive", "storage hive create", NAME),
    read("StorageService/ListDedicatedHives", "storage hive list", NONE),
    change("StorageService/BuyDedicatedHiveBlocks", "storage hive buy-blocks", &["dedicated_hive_id"]),
    read("StorageService/ListStorageBuckets", "storage bucket list", NONE),
    change("StorageService/CreateStorageBucket", "storage bucket create", NAME),
    destroy("StorageService/DeleteStorageBucket", "storage bucket delete", NAME),
    change("StorageService/SetStorageBucketLimit", "storage bucket set-limit", &["bucket_name"]),
    change("StorageService/ClearStorageBucketLimit", "storage bucket clear-limit", &["bucket_name"]),
    read("StorageService/ListStorageKeys", "storage key list", NONE),
    change("StorageService/CreateStorageKey", "storage key create", NAME),
    change("StorageService/SuspendStorageKey", "storage key suspend", KEY),
    change("StorageService/ResumeStorageKey", "storage key resume", KEY),
    destroy("StorageService/DeleteStorageKey", "storage key delete", KEY),
    destroy("StorageService/SuspendStorageKeysByMember", "storage key suspend-by-member", &["created_by"]),
    change("StorageService/DismissStorageKeyCreatorNotice", "storage key dismiss-notice", KEY),

    read("WorkspaceService/ListWorkspaces", "workspace list", NONE),
    change("WorkspaceService/CreateWorkspace", "workspace create", NAME),
    change("WorkspaceService/RenameWorkspace", "workspace rename", WORKSPACE),
    change("WorkspaceService/SetWorkspaceLimits", "workspace limits", WORKSPACE),
    // Its Servers answer nothing on the network until it is resumed.
    destroy("WorkspaceService/SuspendWorkspace", "workspace suspend", WORKSPACE),
    change("WorkspaceService/ResumeWorkspace", "workspace resume", WORKSPACE),
    destroy("WorkspaceService/DeleteWorkspace", "workspace delete", WORKSPACE),
    read("WorkspaceService/GetWorkspaceCost", "cost workspace", WORKSPACE),
    read("WorkspaceService/ListWorkspaceCosts", "cost month", &["month"]),
];

/// The one line each command group shows in help.
pub fn group_help(path: &str) -> &'static str {
    match path {
        "server" => "Servers: create, power, resize, back up and delete",
        "server backup" => "A Server's disk backups",
        "server bmc" => "A Server's virtual BMC (Redfish)",
        "server firewall" => "A Server's firewall",
        "server mail-ports" => "Outbound mail ports",
        "server media" => "Install media",
        "server rescue" => "The rescue system",
        "commitment-order" => "Commitment orders",
        "os" => "Operating systems",
        "location" => "Server locations",
        "ssh-key" => "SSH keys",
        "ipv4" => "IPv4 addresses",
        "custom-os" => "Custom operating systems",
        "private-network" => "Private networks",
        "file-system" => "File Systems",
        "file-system mount" => "A File System's mounts on Servers",
        "load-balancer" => "Load balancers",
        "storage" => "Object Storage",
        "storage hive" => "Dedicated Hives",
        "storage bucket" => "Buckets",
        "storage key" => "Access keys",
        "workspace" => "Workspaces",
        "cost" => "What Workspaces cost",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::descriptors::methods;
    use std::collections::BTreeSet;

    #[test]
    fn every_operation_has_one_command_and_every_row_an_operation() {
        let api: BTreeSet<String> = methods().unwrap().into_iter().map(|m| m.name).collect();
        let rows: BTreeSet<String> = OPS.iter().map(|op| op.rpc.to_string()).collect();
        assert_eq!(rows.len(), OPS.len(), "an operation is listed twice");
        assert_eq!(
            api.difference(&rows).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "operations with no command"
        );
        assert_eq!(
            rows.difference(&api).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "commands with no operation"
        );
    }

    #[test]
    fn command_paths_are_unique_and_no_command_is_also_a_group() {
        let paths: Vec<&str> = OPS.iter().map(|op| op.command).collect();
        let unique: BTreeSet<&&str> = paths.iter().collect();
        assert_eq!(unique.len(), paths.len());
        for path in &paths {
            let group = format!("{path} ");
            assert!(!paths.iter().any(|p| p.starts_with(&group)), "{path}");
        }
    }

    #[test]
    fn every_argument_is_a_field_of_its_request_and_every_group_has_help() {
        let api = methods().unwrap();
        for op in OPS {
            let method = api.iter().find(|m| m.name == op.rpc).unwrap();
            for arg in op.args {
                assert!(
                    method.fields.iter().any(|f| f.name == *arg),
                    "{}: {arg}",
                    op.rpc
                );
            }
            let words: Vec<&str> = op.command.split(' ').collect();
            for n in 1..words.len() {
                let group = words[..n].join(" ");
                assert!(!group_help(&group).is_empty(), "{group}");
            }
        }
    }
}
