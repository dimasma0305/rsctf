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
    for label in [LINK_LABEL, PORT_LABEL] {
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

#[test]
fn exact_runtime_rejects_port_confusion_extra_networks_and_stale_ids() {
    let link = link();
    let reservation = Reservation {
        link: &link,
        _guard: link.launch.try_lock().unwrap(),
    };
    let mut host = docker::challenge_host_config(&challenge(), None, None);
    assert_eq!(host.readonly_rootfs, None);
    host.privileged = Some(false);
    let mut labels = HashMap::from([(OPERATION_LABEL.into(), "test".into())]);
    let mut networks = reservation
        .configure(&mut host, &mut labels, 8080)
        .endpoints_config;
    assert_eq!(host.init, Some(true));
    assert_eq!(host.cap_drop, Some(vec!["ALL".to_string()]));
    assert_eq!(host.readonly_rootfs, Some(true));
    assert_eq!(
        host.security_opt,
        Some(vec!["no-new-privileges:true".to_string()])
    );
    assert_eq!(host.tmpfs, Some(docker::bounded_tmpfs_mounts()));
    assert!(host.port_bindings.is_none());
    assert_eq!(host.publish_all_ports, Some(false));
    let ep = networks.get_mut("private").unwrap();
    ep.ip_address = Some(link.target.to_string());
    ep.endpoint_id = Some("f".repeat(64));
    let id = "c".repeat(64);
    let mut info = ContainerInspectResponse {
        id: Some(id.clone()),
        config: Some(ContainerConfig {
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
    };
    link.check_runtime(&info, &id, 8080, true).unwrap();
    let mut weakened = info.clone();
    weakened.host_config.as_mut().unwrap().readonly_rootfs = Some(false);
    assert!(!isolated_host_matches(&weakened));
    assert!(link.check_runtime(&weakened, &id, 8080, false).is_err());
    let mut unknown = info.clone();
    unknown.mounts = None;
    assert!(!isolated_host_matches(&unknown));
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
    assert!(manager.create(spec(0)).await.is_err());
    let retained = manager
        .find_operation_runtime("test-link:0")
        .await
        .unwrap()
        .unwrap();
    let second = manager.create(spec(1)).await.unwrap();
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
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Ok(mut stream) = open_proxy_link(&first.id, name, first.port).await {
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
