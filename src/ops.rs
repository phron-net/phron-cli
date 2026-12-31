//! The command of every operation: its name and the fields typed without a flag. What it does to what exists (read, change
//! or destroy) is the API description's to say, in its `operation_tier` option.
//! A new operation in the API has no command until it has a row here (a test names it). Before adding one, read its
//! request's comments for a value that replaces or clears when left out: that goes in `guard.rs`.

/// The command of one operation.
#[derive(Debug, Clone, Copy)]
pub struct Op {
    /// `Service/Method`.
    pub rpc: &'static str,
    /// The command path, words separated by spaces.
    pub command: &'static str,
    /// Request fields given as arguments, in order.
    pub args: &'static [&'static str],
}

const fn op(rpc: &'static str, command: &'static str, args: &'static [&'static str]) -> Op {
    Op { rpc, command, args }
}

const SERVER: &[&str] = &["server_id"];
const IPV4: &[&str] = &["ipv4_address_id"];
const IMAGE: &[&str] = &["custom_operating_system_id"];
const NETWORK: &[&str] = &["private_network_id"];
const NETWORK_SERVER: &[&str] = &["private_network_id", "server_id"];
const FILE_SYSTEM: &[&str] = &["file_system_id"];
const BALANCER: &[&str] = &["load_balancer_id"];
const KEY: &[&str] = &["key_id"];
const RULE: &[&str] = &["rule_id"];
const LOCATIONS: &[&str] = &["source_location", "destination_location"];
const WORKSPACE: &[&str] = &["workspace_id"];
const SANDBOX: &[&str] = &["sandbox_id"];
const TEMPLATE: &[&str] = &["template_id"];
const NAME: &[&str] = &["name"];
const NONE: &[&str] = &[];

#[rustfmt::skip]
pub const OPS: &[Op] = &[
    op("ServerService/ListServers", "server list", NONE),
    op("ServerService/GetServer", "server get", SERVER),
    op("ServerService/CreateServer", "server create", NAME),
    op("ServerService/DeleteServer", "server delete", SERVER),
    op("ServerService/StartServer", "server start", SERVER),
    op("ServerService/StopServer", "server stop", SERVER),
    op("ServerService/RebootServer", "server restart", SERVER),
    op("ServerService/ResizeServer", "server resize", SERVER),
    op("ServerService/ChangeServerSeries", "server change-series", SERVER),
    op("ServerService/SetServerIpv6ReverseDns", "server reverse-dns", &["server_id", "reverse_dns"]),
    op("ServerService/QuoteServer", "server quote", NONE),
    op("ServerService/QuoteServerCommitment", "server quote-commitment", NONE),
    op("ServerService/QuoteServerResize", "server quote-resize", SERVER),
    op("ServerService/QuoteServerResizeLimit", "server quote-resize-limit", SERVER),
    op("ServerService/QuoteServerSeriesChange", "server quote-series-change", SERVER),
    op("ServerService/GetServerPricing", "server pricing", NONE),
    op("ServerService/GetServerTraffic", "server traffic", SERVER),
    op("ServerService/GetServerFirewall", "server firewall get", SERVER),
    op("ServerService/ReplaceServerFirewall", "server firewall replace", SERVER),
    op("ServerService/RequestServerMailPorts", "server mail-ports request", SERVER),
    op("ServerService/EnrollServerDiskBackups", "server backup enroll", SERVER),
    op("ServerService/UnenrollServerDiskBackups", "server backup unenroll", SERVER),
    op("ServerService/ListServerDiskBackups", "server backup list", SERVER),
    op("ServerService/CreateServerDiskBackup", "server backup create", SERVER),
    op("ServerService/DeleteServerDiskBackup", "server backup delete", &["server_id", "disk_backup_id"]),
    op("ServerService/RestoreServerDisk", "server backup restore", &["server_id", "disk_backup_id"]),
    op("ServerService/AddServerDisk", "server disk add", SERVER),
    op("ServerService/DeleteServerDisk", "server disk delete", &["server_id", "disk_id"]),
    op("ServerService/AttachInstallMedia", "server media attach", &["server_id", "install_media_id"]),
    op("ServerService/DetachInstallMedia", "server media detach", &["server_id", "install_media_id"]),
    op("ServerService/EnableRescue", "server rescue enable", SERVER),
    op("ServerService/DisableRescue", "server rescue disable", SERVER),
    op("ServerService/EnableServerBmc", "server bmc enable", SERVER),
    op("ServerService/RotateServerBmcCredential", "server bmc rotate", SERVER),
    op("ServerService/DisableServerBmc", "server bmc disable", SERVER),
    op("ServerService/GetCommitmentOrder", "commitment-order get", &["order_id"]),
    op("ServerService/ListOperatingSystems", "os list", NONE),
    op("ServerService/ListServerLocations", "location list", NONE),
    op("ServerService/ListSshKeys", "ssh-key list", NONE),
    op("ServerService/CreateSshKey", "ssh-key create", NAME),
    op("ServerService/DeleteSshKey", "ssh-key delete", &["ssh_key_id"]),
    op("ServerService/ListIpv4Addresses", "ipv4 list", NONE),
    op("ServerService/GetIpv4Address", "ipv4 get", IPV4),
    op("ServerService/CreateIpv4Address", "ipv4 create", &["location"]),
    op("ServerService/DeleteIpv4Address", "ipv4 delete", IPV4),
    op("ServerService/AttachIpv4Address", "ipv4 attach", &["ipv4_address_id", "server_id"]),
    op("ServerService/DetachIpv4Address", "ipv4 detach", IPV4),
    op("ServerService/SetIpv4AddressReverseDns", "ipv4 reverse-dns", &["ipv4_address_id", "reverse_dns"]),
    op("ServerService/CreateCustomOperatingSystem", "custom-os create", NAME),
    op("ServerService/GetCustomOperatingSystem", "custom-os get", IMAGE),
    op("ServerService/ListCustomOperatingSystems", "custom-os list", NONE),
    op("ServerService/UpdateCustomOperatingSystem", "custom-os update", IMAGE),
    op("ServerService/DeleteCustomOperatingSystem", "custom-os delete", IMAGE),
    op("ServerService/CreatePrivateNetwork", "private-network create", NAME),
    op("ServerService/GetPrivateNetwork", "private-network get", NETWORK),
    op("ServerService/ListPrivateNetworks", "private-network list", NONE),
    op("ServerService/UpdatePrivateNetwork", "private-network update", NETWORK),
    op("ServerService/DeletePrivateNetwork", "private-network delete", NETWORK),
    op("ServerService/AttachServerToPrivateNetwork", "private-network attach", NETWORK_SERVER),
    op("ServerService/UpdatePrivateNetworkAttachment", "private-network update-attachment", NETWORK_SERVER),
    op("ServerService/DetachServerFromPrivateNetwork", "private-network detach", NETWORK_SERVER),

    op("FileSystemService/QuoteFileSystem", "file-system quote", NONE),
    op("FileSystemService/CreateFileSystem", "file-system create", NAME),
    op("FileSystemService/GetFileSystem", "file-system get", FILE_SYSTEM),
    op("FileSystemService/ListFileSystems", "file-system list", NONE),
    op("FileSystemService/ResizeFileSystem", "file-system resize", FILE_SYSTEM),
    op("FileSystemService/DeleteFileSystem", "file-system delete", FILE_SYSTEM),
    op("FileSystemService/ResyncFileSystem", "file-system resync", FILE_SYSTEM),
    op("FileSystemService/AttachMount", "file-system mount attach", &["file_system_id", "server_id"]),
    op("FileSystemService/DetachMount", "file-system mount detach", &["mount_id"]),
    op("FileSystemService/ListMounts", "file-system mount list", NONE),

    op("LoadBalancerService/CreateLoadBalancer", "load-balancer create", NAME),
    op("LoadBalancerService/GetLoadBalancer", "load-balancer get", BALANCER),
    op("LoadBalancerService/ListLoadBalancers", "load-balancer list", NONE),
    op("LoadBalancerService/UpdateLoadBalancer", "load-balancer update", BALANCER),
    op("LoadBalancerService/DeleteLoadBalancer", "load-balancer delete", BALANCER),
    op("LoadBalancerService/GetLoadBalancerPricing", "load-balancer pricing", NONE),

    op("StorageService/GetStorageOverview", "storage overview", NONE),
    op("StorageService/GetStorageUsageSeries", "storage usage", &["month"]),
    op("StorageService/GetStorageAvailability", "storage availability", NONE),
    op("StorageService/DeleteStorage", "storage delete", NONE),
    op("StorageService/QuoteDedicatedHive", "storage hive quote", NONE),
    op("StorageService/CreateDedicatedHive", "storage hive create", NAME),
    op("StorageService/ListDedicatedHives", "storage hive list", NONE),
    op("StorageService/BuyDedicatedHiveBlocks", "storage hive buy-blocks", &["dedicated_hive_id"]),
    op("StorageService/ListStorageBuckets", "storage bucket list", NONE),
    op("StorageService/CreateStorageBucket", "storage bucket create", NAME),
    op("StorageService/DeleteStorageBucket", "storage bucket delete", NAME),
    op("StorageService/SetStorageBucketLimit", "storage bucket set-limit", &["bucket_name"]),
    op("StorageService/ClearStorageBucketLimit", "storage bucket clear-limit", &["bucket_name"]),
    op("StorageService/ListStorageReplicationRules", "storage replication list", NONE),
    op("StorageService/CreateStorageReplicationRule", "storage replication create", NONE),
    op("StorageService/UpdateStorageReplicationRule", "storage replication update", RULE),
    op("StorageService/DeleteStorageReplicationRule", "storage replication delete", RULE),
    op("StorageService/CreateStorageLocationReplication", "storage replication location create", LOCATIONS),
    op("StorageService/DeleteStorageLocationReplication", "storage replication location delete", &["location_replication_id"]),
    op("StorageService/ListStorageKeys", "storage key list", NONE),
    op("StorageService/CreateStorageKey", "storage key create", NAME),
    op("StorageService/SuspendStorageKey", "storage key suspend", KEY),
    op("StorageService/ResumeStorageKey", "storage key resume", KEY),
    op("StorageService/DeleteStorageKey", "storage key delete", KEY),
    op("StorageService/SuspendStorageKeysByMember", "storage key suspend-by-member", &["created_by"]),
    op("StorageService/DismissStorageKeyCreatorNotice", "storage key dismiss-notice", KEY),

    op("WorkspaceService/ListWorkspaces", "workspace list", NONE),
    op("WorkspaceService/CreateWorkspace", "workspace create", NAME),
    op("WorkspaceService/RenameWorkspace", "workspace rename", WORKSPACE),
    op("WorkspaceService/SetWorkspaceLimits", "workspace limits", WORKSPACE),
    op("WorkspaceService/SuspendWorkspace", "workspace suspend", WORKSPACE),
    op("WorkspaceService/ResumeWorkspace", "workspace resume", WORKSPACE),
    op("WorkspaceService/DeleteWorkspace", "workspace delete", WORKSPACE),
    op("WorkspaceService/GetWorkspaceCost", "cost workspace", WORKSPACE),
    op("WorkspaceService/ListWorkspaceCosts", "cost month", &["month"]),
    op("WorkspaceService/ListAuditLog", "audit-log list", NONE),

    op("SandboxService/ListSandboxes", "sandbox list", NONE),
    op("SandboxService/GetSandbox", "sandbox get", SANDBOX),
    op("SandboxService/CreateSandbox", "sandbox create", NAME),
    op("SandboxService/PauseSandbox", "sandbox pause", SANDBOX),
    op("SandboxService/ResumeSandbox", "sandbox resume", SANDBOX),
    op("SandboxService/ForkSandbox", "sandbox fork", SANDBOX),
    op("SandboxService/DeleteSandbox", "sandbox delete", SANDBOX),
    op("SandboxService/SetSandboxTimeouts", "sandbox timeouts", SANDBOX),
    op("SandboxService/ListSandboxPorts", "sandbox ports", SANDBOX),
    op("SandboxService/SetSandboxPortAccess", "sandbox port-access", &["sandbox_id", "port", "access"]),
    op("SandboxService/RotateSandboxAccessToken", "sandbox rotate-token", SANDBOX),
    op("SandboxService/GetSandboxLogs", "sandbox logs", SANDBOX),
    op("SandboxService/GetSandboxQuota", "sandbox quota", NONE),
    op("SandboxService/GetSandboxMetrics", "sandbox metrics", SANDBOX),
    op("SandboxService/SetSandboxStableName", "sandbox stable-name", &["sandbox_id", "name"]),
    op("SandboxService/SetSandboxEgressPolicy", "sandbox egress", SANDBOX),
    op("SandboxService/SetSandboxFileSystems", "sandbox file-systems", SANDBOX),
    op("SandboxService/SetSandboxPrivateNetworks", "sandbox private-networks", SANDBOX),
    op("SandboxService/SetSandboxPrivateNetworkPorts", "sandbox private-network-ports", &["sandbox_id", "private_network_id"]),
    op("SandboxService/RunSandboxCommand", "sandbox run", &["sandbox_id", "command"]),
    op("SandboxService/ReadSandboxFile", "sandbox files read", &["sandbox_id", "path"]),
    op("SandboxService/WriteSandboxFiles", "sandbox files write", SANDBOX),
    op("SandboxService/ListWorkspaceSecrets", "sandbox secret list", NONE),
    op("SandboxService/CreateWorkspaceSecret", "sandbox secret create", NAME),
    op("SandboxService/DeleteWorkspaceSecret", "sandbox secret delete", &["secret_id"]),
    op("SandboxService/ListSandboxTemplates", "sandbox template list", NONE),
    op("SandboxService/GetSandboxTemplate", "sandbox template get", TEMPLATE),
    op("SandboxService/CreateSandboxTemplate", "sandbox template create", NONE),
    op("SandboxService/BuildSandboxTemplate", "sandbox template build", NONE),
    op("SandboxService/PublishSandboxTemplateVersion", "sandbox template publish", TEMPLATE),
    op("SandboxService/ListSandboxTemplateVersions", "sandbox template versions", TEMPLATE),
    op("SandboxService/GetSandboxTemplateBuildLog", "sandbox template build-log", &["version_id"]),
    op("SandboxService/DeleteSandboxTemplate", "sandbox template delete", TEMPLATE),
];

/// The one line each command group shows in help.
pub fn group_help(path: &str) -> &'static str {
    match path {
        "server" => "Servers: create, power, resize, back up and delete",
        "server backup" => "A Server's disk backups",
        "server disk" => "Extra hard disks of an A-MTS Server (no backup covers them)",
        "server bmc" => "A Server's virtual BMC (Redfish)",
        "server firewall" => "A Server's firewall",
        "server mail-ports" => "Outbound mail ports",
        "server media" => "Install media",
        "server rescue" => "The rescue system",
        "commitment-order" => "Commitment orders",
        "os" => "Operating systems",
        "api-key" => "Phron API keys, for Sandbox client libraries and inference",
        "location" => "Server locations",
        "ssh-key" => "SSH keys",
        "ipv4" => "IPv4 addresses",
        "custom-os" => "Custom operating systems",
        "private-network" => "Private networks",
        "file-system" => "Shared File Systems",
        "file-system mount" => "A Shared File System's mounts on Servers",
        "load-balancer" => "Load balancers",
        "storage" => "Object Storage",
        "storage hive" => "Dedicated Hives",
        "storage bucket" => "Buckets",
        "storage key" => "Access keys",
        "storage replication" => "Buckets copied into other buckets, and how far each copy has got",
        "storage replication location" => {
            "Every bucket of a location or dedicated storage copied to another"
        }
        "workspace" => "Workspaces",
        "cost" => "What Workspaces cost",
        "audit-log" => "Who did what to your Servers and Sandboxes, and when",
        "sandbox" => {
            "Sandboxes: create, pause and delete them, run commands, work with files and connect with SSH"
        }
        "sandbox files" => "A Sandbox's files",
        "sandbox secret" => "Workspace secrets that Sandboxes send as headers",
        "sandbox template" => "Sandbox Templates: what Sandboxes start from",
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
