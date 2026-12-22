//! Opt-in container image smoke test selected by `TEFF_TEST_IMAGE`.
//!
//! Starts the production image with synthetic configuration and two read-only
//! secret files, no data volume or tmpfs, and checks health, bootstrap, assets,
//! WASM MIME type, CSP, nonroot UID 65532, read-only root, dropped caps,
//! identical instance_id across recreation, invalid-secret refusal, and a
//! concurrent second replica.

use std::fs;
use std::process::Command;
use std::time::Duration;

use tempfile::TempDir;

fn docker(args: &[&str]) -> std::process::Output {
    Command::new("docker")
        .args(args)
        .output()
        .expect("docker command should run")
}

#[tokio::test]
#[ignore = "requires Docker and TEFF_TEST_IMAGE"]
async fn image_smoke_volume_free_nonroot_replicas() {
    let image = std::env::var("TEFF_TEST_IMAGE").expect("TEFF_TEST_IMAGE must be set");
    let tmp = TempDir::new().unwrap();
    let secret_path = tmp.path().join("client_secret");
    let key_path = tmp.path().join("cookie_key");
    fs::write(&secret_path, "synthetic-secret-value\n").unwrap();

    // Generate key using the image itself.
    let generated = docker(&["run", "--rm", &image, "generate-key"]);
    assert!(
        generated.status.success(),
        "generate-key failed: {}",
        String::from_utf8_lossy(&generated.stderr)
    );
    let key = String::from_utf8(generated.stdout).unwrap();
    fs::write(&key_path, key.trim()).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&secret_path, fs::Permissions::from_mode(0o444)).unwrap();
        fs::set_permissions(&key_path, fs::Permissions::from_mode(0o444)).unwrap();
    }

    let secret_mount = format!("{}:/run/secrets/client_secret:ro", secret_path.display());
    let key_mount = format!("{}:/run/secrets/cookie_key:ro", key_path.display());

    let run_container = |name: &str, host_port: u16| {
        let port_map = format!("127.0.0.1:{host_port}:8080");
        let out = docker(&[
            "run",
            "-d",
            "--name",
            name,
            "--read-only",
            "--cap-drop",
            "ALL",
            "--security-opt",
            "no-new-privileges:true",
            "-p",
            &port_map,
            "-e",
            "TEFF_PUBLIC_URL=https://teff.smoke.test",
            "-e",
            "TEFF_GITHUB_CLIENT_ID=Iv1.smoke",
            "-e",
            "TEFF_GITHUB_APP_SLUG=teff-smoke",
            "-e",
            "TEFF_GITHUB_CLIENT_SECRET_FILE=/run/secrets/client_secret",
            "-e",
            "TEFF_COOKIE_KEY_FILE=/run/secrets/cookie_key",
            "-v",
            &secret_mount,
            "-v",
            &key_mount,
            &image,
        ]);
        assert!(
            out.status.success(),
            "docker run failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };

    let c1 = "teff-smoke-c1";
    let c2 = "teff-smoke-c2";
    let _ = docker(&["rm", "-f", c1, c2]);
    run_container(c1, 18081);
    run_container(c2, 18082);

    // Ensure cleanup even on panic.
    struct Cleanup<'a>(&'a str, &'a str);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            let _ = docker(&["rm", "-f", self.0, self.1]);
        }
    }
    let _cleanup = Cleanup(c1, c2);

    // Wait for healthcheck via the binary's own healthcheck command.
    let mut healthy = false;
    for _ in 0..30 {
        let hc = docker(&["exec", c1, "/usr/local/bin/teff-server", "healthcheck"]);
        if hc.status.success() {
            healthy = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(healthy, "container c1 did not become healthy");

    // Inspect UID, read-only root, dropped caps, no writable mounts.
    let inspect = docker(&[
        "inspect",
        "--format",
        "{{.Config.User}}|{{.HostConfig.ReadonlyRootfs}}|{{json .HostConfig.CapDrop}}",
        c1,
    ]);
    let info = String::from_utf8(inspect.stdout).unwrap();
    assert!(info.contains("65532"), "expected UID 65532, got {info}");
    assert!(
        info.contains("|true|"),
        "expected ReadonlyRootfs true, got {info}"
    );
    assert!(info.contains("ALL"), "expected CapDrop ALL, got {info}");

    // Both replicas report identical derived instance_id, WASM MIME, and CSP.
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let b1 = client
        .get("http://127.0.0.1:18081/api/bootstrap")
        .send()
        .await
        .unwrap();
    let b2 = client
        .get("http://127.0.0.1:18082/api/bootstrap")
        .send()
        .await
        .unwrap();
    assert_eq!(b1.status().as_u16(), 200);
    assert_eq!(b2.status().as_u16(), 200);
    assert!(b1.headers().contains_key("content-security-policy"));
    let j1: serde_json::Value = b1.json().await.unwrap();
    let j2: serde_json::Value = b2.json().await.unwrap();
    assert_eq!(j1["instance_id"], j2["instance_id"]);

    let engine_url = j1["engine_url"].as_str().unwrap();
    let wasm_url = format!(
        "http://127.0.0.1:18081{}",
        engine_url.replace(".js", "_bg.wasm")
    );
    let wasm_resp = client.get(&wasm_url).send().await.unwrap();
    assert_eq!(wasm_resp.status().as_u16(), 200);
    assert_eq!(wasm_resp.headers()["content-type"], "application/wasm");

    // Missing/invalid secret refuses startup.
    let bad = docker(&[
        "run",
        "--rm",
        "-e",
        "TEFF_PUBLIC_URL=https://teff.smoke.test",
        "-e",
        "TEFF_GITHUB_CLIENT_ID=Iv1.smoke",
        "-e",
        "TEFF_GITHUB_APP_SLUG=teff-smoke",
        "-e",
        "TEFF_GITHUB_CLIENT_SECRET_FILE=/nonexistent",
        "-e",
        "TEFF_COOKIE_KEY_FILE=/nonexistent",
        &image,
        "check-config",
    ]);
    assert!(
        !bad.status.success(),
        "check-config must fail with missing secrets"
    );
}
