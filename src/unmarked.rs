//! The operations that destroy nothing, for an API description that carries no `operation_tier` at all, as the releases of the
//! public API up to v0.106.0 do. It is read only then. An operation that is not listed is destructive.
//!
//! Delete this file once `api/phron.binpb` carries the option: a test fails until it is gone.

pub const READ: &[&str] = &[
    "ServerService/ListServers",
    "ServerService/GetServer",
    "ServerService/QuoteServer",
    "ServerService/QuoteServerCommitment",
    "ServerService/QuoteServerResize",
    "ServerService/QuoteServerResizeLimit",
    "ServerService/QuoteServerSeriesChange",
    "ServerService/GetServerPricing",
    "ServerService/GetServerTraffic",
    "ServerService/GetServerFirewall",
    "ServerService/ListServerDiskBackups",
    "ServerService/GetCommitmentOrder",
    "ServerService/ListOperatingSystems",
    "ServerService/ListServerLocations",
    "ServerService/ListSshKeys",
    "ServerService/ListIpv4Addresses",
    "ServerService/GetIpv4Address",
    "ServerService/GetCustomOperatingSystem",
    "ServerService/ListCustomOperatingSystems",
    "ServerService/GetPrivateNetwork",
    "ServerService/ListPrivateNetworks",
    "FileSystemService/QuoteFileSystem",
    "FileSystemService/GetFileSystem",
    "FileSystemService/ListFileSystems",
    "FileSystemService/ListMounts",
    "LoadBalancerService/GetLoadBalancer",
    "LoadBalancerService/ListLoadBalancers",
    "LoadBalancerService/GetLoadBalancerPricing",
    "StorageService/GetStorageOverview",
    "StorageService/GetStorageUsageSeries",
    "StorageService/GetStorageAvailability",
    "StorageService/QuoteDedicatedHive",
    "StorageService/ListDedicatedHives",
    "StorageService/ListStorageBuckets",
    "StorageService/ListStorageKeys",
    "WorkspaceService/ListWorkspaces",
    "WorkspaceService/GetWorkspaceCost",
    "WorkspaceService/ListWorkspaceCosts",
];

pub const CHANGE: &[&str] = &[
    "ServerService/CreateServer",
    "ServerService/StartServer",
    "ServerService/StopServer",
    "ServerService/RebootServer",
    "ServerService/ResizeServer",
    "ServerService/ChangeServerSeries",
    "ServerService/SetServerIpv6ReverseDns",
    "ServerService/ReplaceServerFirewall",
    "ServerService/RequestServerMailPorts",
    "ServerService/EnrollServerDiskBackups",
    "ServerService/CreateServerDiskBackup",
    "ServerService/AttachInstallMedia",
    "ServerService/DetachInstallMedia",
    "ServerService/EnableRescue",
    "ServerService/DisableRescue",
    "ServerService/EnableServerBmc",
    "ServerService/RotateServerBmcCredential",
    "ServerService/DisableServerBmc",
    "ServerService/CreateSshKey",
    "ServerService/CreateIpv4Address",
    "ServerService/AttachIpv4Address",
    "ServerService/DetachIpv4Address",
    "ServerService/SetIpv4AddressReverseDns",
    "ServerService/CreateCustomOperatingSystem",
    "ServerService/UpdateCustomOperatingSystem",
    "ServerService/CreatePrivateNetwork",
    "ServerService/UpdatePrivateNetwork",
    "ServerService/AttachServerToPrivateNetwork",
    "ServerService/UpdatePrivateNetworkAttachment",
    "ServerService/DetachServerFromPrivateNetwork",
    "FileSystemService/ResizeFileSystem",
    "FileSystemService/ResyncFileSystem",
    "FileSystemService/AttachMount",
    "FileSystemService/DetachMount",
    "LoadBalancerService/CreateLoadBalancer",
    "LoadBalancerService/UpdateLoadBalancer",
    "StorageService/CreateDedicatedHive",
    "StorageService/BuyDedicatedHiveBlocks",
    "StorageService/CreateStorageBucket",
    "StorageService/SetStorageBucketLimit",
    "StorageService/ClearStorageBucketLimit",
    "StorageService/CreateStorageKey",
    "StorageService/SuspendStorageKey",
    "StorageService/ResumeStorageKey",
    "StorageService/DismissStorageKeyCreatorNotice",
    "WorkspaceService/CreateWorkspace",
    "WorkspaceService/RenameWorkspace",
    "WorkspaceService/SetWorkspaceLimits",
    "WorkspaceService/ResumeWorkspace",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::descriptors::{description_is_marked, methods};
    use crate::ops::OPS;
    use cli_engine::Tier;

    #[test]
    fn it_is_deleted_once_the_api_description_carries_the_tiers() {
        assert!(
            !description_is_marked().unwrap(),
            "api/phron.binpb says each operation's tier: delete src/unmarked.rs and what reads it"
        );
    }

    #[test]
    fn every_entry_is_an_operation_listed_once() {
        let mut seen = std::collections::BTreeSet::new();
        for rpc in READ.iter().chain(CHANGE) {
            assert!(seen.insert(rpc), "{rpc} is listed twice");
            assert!(
                OPS.iter().any(|op| op.rpc == *rpc),
                "{rpc}: no such operation"
            );
        }
    }

    #[test]
    fn what_it_does_not_list_is_destructive() {
        let destructive: Vec<String> = methods()
            .unwrap()
            .into_iter()
            .filter(|m| m.tier == Tier::Destructive)
            .map(|m| m.name)
            .collect();
        assert_eq!(destructive.len(), 17);
        for rpc in [
            "ServerService/DeleteServer",
            "StorageService/DeleteStorage",
            "WorkspaceService/SuspendWorkspace",
            "WorkspaceService/DeleteWorkspace",
        ] {
            assert!(destructive.iter().any(|name| name == rpc), "{rpc}");
        }
    }
}
