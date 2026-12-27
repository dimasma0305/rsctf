#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::services::container::{
    docker, tests::fingerprint_spec, ContainerManager, OPERATION_LABEL,
};
use bollard::models::{
    ContainerConfig, ContainerState, Ipam, IpamConfig, NetworkContainer, NetworkSettings,
};

fn challenge() -> ContainerSpec {
    ContainerSpec {
        game_kind: GameKind::Jeopardy,
        network_mode: NetworkMode::Isolated,
        proxy_only: true,
        ad_network: None,
        flag: None,
        ..fingerprint_spec()
    }
}

#[test]
fn admission_never_converts_direct_vpn_open_callback_or_exec_workloads() {
    let valid = challenge();
    assert!(eligible(&valid));
    for invalid in [
        ContainerSpec {
            game_kind: GameKind::AttackDefense,
            ..challenge()
        },
        ContainerSpec {
            game_kind: GameKind::KingOfTheHill,
            ..challenge()
        },
        ContainerSpec {
            network_mode: NetworkMode::Open,
            ..challenge()
        },
        ContainerSpec {
            publish_port: false,
            ..challenge()
        },
        ContainerSpec {
            proxy_only: false,
            ..challenge()
        },
        ContainerSpec {
            operation_id: None,
            ..challenge()
        },
        ContainerSpec {
            allow_egress: true,
            ..challenge()
        },
        ContainerSpec {
            control_plane_callback_ports: vec![8080],
            ..challenge()
        },
        ContainerSpec {
            runtime_profile: Some("another".into()),
            ..challenge()
        },
        ContainerSpec {
            ad_network: Some("service".into()),
            ..challenge()
        },
    ] {
        assert!(!eligible(&invalid));
    }
}

#[test]
fn isolated_images_need_no_label_but_must_prove_volume_free_and_cannot_claim_a_link() {
    let spec = challenge();
    let image = |config| bollard::models::ImageInspect {
        config: Some(config),
        ..Default::default()
    };
    assert!(validate_image(&spec, &image(ContainerConfig::default())).is_ok());
    assert!(validate_image(&spec, &bollard::models::ImageInspect::default()).is_err());
    let volume = image(ContainerConfig {
        volumes: Some(HashMap::from([("/data".into(), Default::default())])),
        ..Default::default()
    });
    assert!(validate_image(&spec, &volume).is_err());
    for label in [LINK_LABEL, PORT_LABEL, deployment::LABEL] {
        let forged = image(ContainerConfig {
            labels: Some(HashMap::from([(label.into(), "forged".into())])),
            ..Default::default()
        });
        assert!(validate_image(&spec, &forged).is_err());
        assert!(validate_image(&fingerprint_spec(), &forged).is_err());
    }
}

#[test]
fn disabled_links_never_adopt_or_retire_isolated_containers() {
    let ordinary = ContainerSpec {
        proxy_only: false,
        ..challenge()
    };
    let matches = |labels: &HashMap<String, String>| {
        let existing = ContainerInspectResponse {
            config: Some(ContainerConfig {
                labels: Some(labels.clone()),
                ..Default::default()
            }),
            ..Default::default()
        };
        placement_matches(&existing, &ordinary)
    };
    let mut labels = HashMap::new();
    assert!(matches(&labels));
    labels.insert(LINK_LABEL.into(), link().id);
    assert!(!matches(&labels));
    labels.insert(PORT_LABEL.into(), ordinary.expose_port.to_string());
    assert!(!matches(&labels));
    labels.remove(LINK_LABEL);
    assert!(!matches(&labels));
    labels.clear();
    labels.insert(deployment::LABEL.into(), "forged".into());
    assert!(!matches(&labels));
}

fn link() -> Link {
    Link {
        owner: "a".repeat(64),
        name: "private".into(),
        id: "b".repeat(64),
        owner_ip: Ipv4Addr::new(172, 30, 251, 2),
        target: Ipv4Addr::new(172, 30, 251, 3),
        launch: Mutex::new(0),
    }
}

#[test]
fn one_workload_per_owner_link_and_no_host_gateway() {
    let link = link();
    let peer = |ip: &str| NetworkContainer {
        ipv4_address: Some(ip.to_string()),
        ..Default::default()
    };
    let mut network = Network {
        name: Some(link.name.clone()),
        id: Some(link.id.clone()),
        scope: Some("local".into()),
        driver: Some("bridge".into()),
        enable_ipv6: Some(false),
        internal: Some(true),
        labels: Some(HashMap::from([("rsctf.proxy-link".into(), "v1".into())])),
        options: Some(HashMap::from([(
            "com.docker.network.bridge.gateway_mode_ipv4".into(),
            "isolated".into(),
        )])),
        ipam: Some(Ipam {
            config: Some(vec![IpamConfig {
                subnet: Some("172.30.251.0/29".into()),
                ..Default::default()
            }]),
            ..Default::default()
        }),
        containers: Some(HashMap::from([(
            link.owner.clone(),
            peer("172.30.251.2/29"),
        )])),
        ..Default::default()
    };
    assert_eq!(link.peer(&network).unwrap(), None);
    for wrong in [
        Network {
            enable_ipv6: Some(true),
            ..network.clone()
        },
        Network {
            internal: Some(false),
            ..network.clone()
        },
        Network {
            labels: None,
            ..network.clone()
        },
        Network {
            options: None,
            ..network.clone()
        },
        Network {
            id: Some("d".repeat(64)),
            ..network.clone()
        },
        Network {
            containers: None,
            ..network.clone()
        },
    ] {
        assert!(link.peer(&wrong).is_err());
    }
    let workload = "c".repeat(64);
    network
        .containers
        .as_mut()
        .unwrap()
        .insert(workload.clone(), peer("172.30.251.3/29"));
    assert_eq!(link.peer(&network).unwrap(), Some(workload.as_str()));
    network
        .containers
        .as_mut()
        .unwrap()
        .insert("d".repeat(64), peer("172.30.251.4/29"));
    assert!(link.peer(&network).is_err());
}

fn runtime(link: &Link, user: &str, readonly: bool) -> ContainerInspectResponse {
    let reservation = Reservation {
        link,
        _guard: link.launch.try_lock().unwrap(),
    };
    let spec = challenge();
    let image = bollard::models::ImageInspect {
        id: Some(format!("sha256:{}", "c".repeat(64))),
        repo_digests: Some(vec![spec.image.clone()]),
        config: Some(ContainerConfig {
            user: Some(user.into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut host = docker::challenge_host_config(&spec, None, None);
    assert_eq!(host.readonly_rootfs, None);
    if readonly {
        host.readonly_rootfs = Some(true);
    }
    let before = host.clone();
    let mut labels = HashMap::from([
        (OPERATION_LABEL.into(), spec.operation_id.clone().unwrap()),
        (
            docker::LAUNCH_SPEC_LABEL.into(),
            docker::launch_spec_fingerprint(&spec),
        ),
    ]);
    let mut networks = reservation
        .configure(&mut host, &mut labels, &spec, &image)
        .unwrap()
        .endpoints_config;
    assert_eq!(host.init, Some(true));
    assert_eq!(host.cap_drop, before.cap_drop);
    assert_eq!(host.readonly_rootfs, before.readonly_rootfs);
    assert_eq!(host.security_opt, before.security_opt);
    assert_eq!(host.tmpfs, before.tmpfs);
    assert!(host.port_bindings.is_none());
    assert_eq!(host.publish_all_ports, Some(false));
    // Docker materializes both default booleans on inspect.
    host.privileged = Some(false);
    host.readonly_rootfs = Some(readonly);
    let ep = networks.get_mut("private").unwrap();
    ep.ip_address = Some(link.target.to_string());
    ep.endpoint_id = Some("f".repeat(64));
    ContainerInspectResponse {
        id: Some("c".repeat(64)),
        image: image.id,
        config: Some(ContainerConfig {
            image: Some(spec.image),
            user: Some(user.into()),
            labels: Some(labels),
            ..Default::default()
        }),
        mounts: Some(Vec::new()),
        host_config: Some(host),
        state: Some(ContainerState {
            running: Some(true),
            ..Default::default()
        }),
        network_settings: Some(NetworkSettings {
            networks: Some(networks),
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[test]
fn exact_runtime_rejects_port_confusion_extra_networks_and_stale_ids() {
    let link = link();
    let mut info = runtime(&link, "", false);
    let id = info.id.clone().unwrap();
    link.check_runtime(&info, &id, 8080, true).unwrap();
    let mut unknown = info.clone();
    unknown.mounts = None;
    assert!(!deployment::matches(&unknown));
    assert!(link.check_runtime(&unknown, &id, 8080, true).is_err());
    assert!(link.check_runtime(&info, &id, 8081, true).is_err());
    assert!(link
        .check_runtime(&info, &"d".repeat(64), 8080, true)
        .is_err());
    info.host_config.as_mut().unwrap().publish_all_ports = Some(true);
    assert!(link.check_runtime(&info, &id, 8080, true).is_err());
    info.host_config.as_mut().unwrap().publish_all_ports = Some(false);
    info.network_settings
        .as_mut()
        .unwrap()
        .networks
        .as_mut()
        .unwrap()
        .insert("other".into(), EndpointSettings::default());
    assert!(link.check_runtime(&info, &id, 8080, false).is_err());
}

#[test]
fn deployment_policy_survives_inspection_without_permitting_drift() {
    let link = link();
    for (user, readonly) in [("", false), ("1001:2002", false), ("1001:2002", true)] {
        let info = runtime(&link, user, readonly);
        let id = info.id.as_deref().unwrap();
        for running in [false, true] {
            link.check_runtime(&info, id, 8080, running).unwrap();
            let reject = |change: fn(&mut ContainerInspectResponse)| {
                let mut altered = info.clone();
                change(&mut altered);
                assert!(link.check_runtime(&altered, id, 8080, running).is_err());
            };
            let mut changed = info.clone();
            changed.host_config.as_mut().unwrap().readonly_rootfs = Some(!readonly);
            assert!(link.check_runtime(&changed, id, 8080, running).is_err());
            reject(|i| i.host_config.as_mut().unwrap().readonly_rootfs = None);
            reject(|i| i.config.as_mut().unwrap().user = Some("different".into()));
            reject(|i| i.image = Some(format!("sha256:{}", "d".repeat(64))));
            reject(|i| {
                i.config
                    .as_mut()
                    .unwrap()
                    .labels
                    .as_mut()
                    .unwrap()
                    .remove(deployment::LABEL);
            });
            reject(|i| {
                i.config
                    .as_mut()
                    .unwrap()
                    .labels
                    .as_mut()
                    .unwrap()
                    .insert(OPERATION_LABEL.into(), "other".into());
            });
            reject(|i| {
                i.config
                    .as_mut()
                    .unwrap()
                    .labels
                    .as_mut()
                    .unwrap()
                    .insert(docker::LAUNCH_SPEC_LABEL.into(), "e".repeat(64));
            });
        }
    }
}

#[test]
fn isolated_deployments_reject_unsafe_overrides_and_unknown_mounts() {
    let link = link();
    let info = runtime(&link, "", false);
    let reject = |change: fn(&mut HostConfig)| {
        let mut altered = info.clone();
        change(altered.host_config.as_mut().unwrap());
        for running in [true, false] {
            assert!(link
                .check_runtime(&altered, info.id.as_deref().unwrap(), 8080, running)
                .is_err());
        }
    };
    reject(|h| h.privileged = Some(true));
    reject(|h| h.privileged = None);
    reject(|h| h.network_mode = Some("host".into()));
    reject(|h| h.ipc_mode = Some("host".into()));
    reject(|h| h.pid_mode = Some("host".into()));
    reject(|h| h.uts_mode = Some("host".into()));
    reject(|h| h.userns_mode = Some("host".into()));
    reject(|h| h.cap_add = Some(vec!["NET_ADMIN".into()]));
    reject(|h| h.cap_drop = Some(vec!["ALL".into()]));
    reject(|h| h.group_add = Some(vec!["1".into()]));
    reject(|h| h.devices = Some(vec![Default::default()]));
    reject(|h| h.security_opt = Some(vec!["seccomp=unconfined".into()]));
    reject(|h| h.binds = Some(vec!["/var/run/docker.sock:/run/docker.sock".into()]));
    reject(|h| h.volumes_from = Some(vec!["other".into()]));
    reject(|h| h.mounts = Some(vec![Default::default()]));
    reject(|h| h.tmpfs = Some(docker::bounded_tmpfs_mounts()));
    let mut mounted = info.clone();
    mounted.mounts = Some(vec![Default::default()]);
    assert!(!deployment::matches(&mounted));
}

#[test]
fn legacy_links_require_the_complete_original_policy() {
    let link = link();
    let mut info = runtime(&link, "65532:65532", true);
    let host = info.host_config.as_mut().unwrap();
    host.security_opt = Some(vec!["no-new-privileges:true".into()]);
    host.cap_drop = Some(vec!["ALL".into()]);
    host.tmpfs = Some(docker::bounded_tmpfs_mounts());
    assert!(!deployment::matches(&info));
    info.config
        .as_mut()
        .unwrap()
        .labels
        .as_mut()
        .unwrap()
        .remove(deployment::LABEL);
    link.check_runtime(&info, info.id.as_deref().unwrap(), 8080, true)
        .unwrap();
    let mut altered = info.clone();
    altered.host_config.as_mut().unwrap().readonly_rootfs = Some(false);
    assert!(!deployment::matches(&altered));
    info.host_config.as_mut().unwrap().cap_drop = None;
    assert!(!deployment::matches(&info));
}

#[tokio::test]
#[ignore = "requires the dedicated proxy-links Compose owner and disposable PostgreSQL"]
async fn docker_isolated_proxy_links_recover_and_reject_reused_addresses() {
    use std::sync::atomic::Ordering;
    use std::time::Duration;
    use tokio::io::AsyncReadExt;

    let fixture = crate::utils::test_database::TestDatabase::new("proxy_links").await;
    let db = sea_orm::SqlxPostgresConnector::from_sqlx_postgres_pool(fixture.pool.clone());
    ad_vpn::acquire_instance_lease(&db).await.unwrap();
    let monitor = ad_vpn::start_instance_lease_monitor();
    initialize_proxy_links(&AppConfig::from_env(), "docker")
        .await
        .unwrap();
    let manager = DockerContainerManager::connect().unwrap();
    let image = std::env::var("RSCTF_LINK_TEST_IMAGE").unwrap();
    let spec = |slot| ContainerSpec {
        image: image.clone(),
        operation_id: Some(format!("test-link:{slot}")),
        ..challenge()
    };
    manager
        .simulated_start_failure
        .store(true, Ordering::Release);
    let failure = manager.create(spec(0)).await.unwrap_err();
    assert!(
        matches!(
            failure,
            AppError::ContainerRuntimeUnavailable {
                phase: crate::utils::error::ContainerRuntimePhase::NetworkAttach,
                ..
            }
        ),
        "the fixture must reach the simulated start failure, got {failure:?}"
    );
    assert!(!manager.simulated_start_failure.load(Ordering::Acquire));
    let retained = manager
        .find_operation_runtime("test-link:0")
        .await
        .unwrap()
        .unwrap();
    let second = manager.create(spec(1)).await.unwrap();
    let mut changed = spec(0);
    changed.expose_port += 1;
    assert!(manager.create(changed).await.is_err());
    let first = manager.create(spec(0)).await.unwrap();
    assert_eq!(retained, first.id);
    assert_eq!(manager.create(spec(0)).await.unwrap().id, first.id);
    assert_ne!(first.ip, second.ip);
    assert!(manager.create(spec(2)).await.is_err());
    let name = first.ip.strip_prefix(LINK_PREFIX).unwrap();
    let other = second.ip.strip_prefix(LINK_PREFIX).unwrap();
    assert!(open_proxy_link(&first.id, other, first.port).await.is_err());
    assert!(open_proxy_link(&first.id, name, first.port + 1)
        .await
        .is_err());
    for (instance, slot) in [(&first, name), (&second, other)] {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Ok(mut stream) = open_proxy_link(&instance.id, slot, instance.port).await {
                    let mut message = [0; 5];
                    stream.read_exact(&mut message).await.unwrap();
                    assert_eq!(&message, b"ready");
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .unwrap();
    }
    // Rebuild the owner's inventory from Docker, as on process restart.
    let recovered = Pool::load(&std::env::var(SETTING).unwrap()).await.unwrap();
    let slot = |name: &str| recovered.links.iter().find(|l| l.name == name).unwrap();
    let owner = tokio::net::TcpListener::bind((slot(name).owner_ip, 0))
        .await
        .unwrap();
    let checks = manager
        .exec(
            &first.id,
            vec![
                "python3".into(),
                "-B".into(),
                "/fixture.py".into(),
                "check".into(),
                owner.local_addr().unwrap().to_string(),
                format!("{}:{}", slot(other).target, second.port),
            ],
        )
        .await
        .unwrap();
    assert_eq!(checks.trim(), "isolated");
    assert!(
        tokio::time::timeout(Duration::from_millis(100), owner.accept())
            .await
            .is_err()
    );
    slot(name)
        .endpoint(&manager, &first.id, first.port)
        .await
        .unwrap();
    manager.destroy(&first.id).await.unwrap();
    let next = manager.create(spec(2)).await.unwrap();
    assert_eq!(first.ip, next.ip);
    assert!(open_proxy_link(&first.id, name, first.port).await.is_err());
    manager.destroy(&second.id).await.unwrap();
    manager.destroy(&next.id).await.unwrap();
    for link in &POOL.get().unwrap().links {
        let network = manager.inspect_network(&link.id).await.unwrap().unwrap();
        assert!(link.peer(&network).unwrap().is_none());
    }
    ad_vpn::release_instance_lease().await.unwrap();
    monitor.await.unwrap();
    assert!(open_proxy_link(&next.id, name, next.port).await.is_err());
    drop(db);
    fixture.close().await;
}
