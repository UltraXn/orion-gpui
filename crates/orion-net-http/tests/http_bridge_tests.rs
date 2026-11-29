use orion_net_http::{ApprovalDecisionOutcome, HttpError, HttpGatewayClient};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[tokio::test]
async fn test_post_approval_decision_and_id_validation() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = [0u8; 1024];
            let n = socket.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            if req.contains("token-conflict") {
                let resp = "HTTP/1.1 409 Conflict\r\nContent-Type: application/json\r\nContent-Length: 25\r\n\r\n{\"error\":\"already done\"}";
                socket.write_all(resp.as_bytes()).await.unwrap();
            } else if req.contains("token-expired") {
                let resp = "HTTP/1.1 410 Gone\r\nContent-Type: application/json\r\nContent-Length: 22\r\n\r\n{\"error\":\"expired\"}";
                socket.write_all(resp.as_bytes()).await.unwrap();
            } else if req.contains("token-notfound") {
                let resp = "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: 24\r\n\r\n{\"error\":\"not found\"}";
                socket.write_all(resp.as_bytes()).await.unwrap();
            } else {
                let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 15\r\n\r\n{\"ok\":true}";
                socket.write_all(resp.as_bytes()).await.unwrap();
            }
        }
    });

    let client =
        HttpGatewayClient::new(format!("http://{}", addr), Some("fake_bridge_token".into()))
            .unwrap();
    let res_ok = client
        .post_approval_decision("token-ok", true)
        .await
        .unwrap();
    assert_eq!(res_ok, ApprovalDecisionOutcome::Applied);

    let res_conflict = client
        .post_approval_decision("token-conflict", false)
        .await
        .unwrap();
    assert_eq!(res_conflict, ApprovalDecisionOutcome::Conflict);

    let res_expired = client
        .post_approval_decision("token-expired", true)
        .await
        .unwrap();
    assert_eq!(res_expired, ApprovalDecisionOutcome::Expired);

    let res_notfound = client
        .post_approval_decision("token-notfound", false)
        .await
        .unwrap();
    assert_eq!(res_notfound, ApprovalDecisionOutcome::NotFound);

    let res_bad = client.post_approval_decision("../hack", true).await;
    assert!(matches!(res_bad, Err(HttpError::Request(_))));
}

#[tokio::test]
async fn test_abort_coding_job() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = [0u8; 1024];
            let n = socket.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            if req.contains("job-404") {
                let resp = "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: 26\r\n\r\n{\"error\":\"Job not found\"}";
                socket.write_all(resp.as_bytes()).await.unwrap();
            } else {
                let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 42\r\n\r\n{\"ok\":true,\"job_id\":\"job-1\",\"aborted\":true}";
                socket.write_all(resp.as_bytes()).await.unwrap();
            }
        }
    });

    let client =
        HttpGatewayClient::new(format!("http://{}", addr), Some("fake_bridge_token".into()))
            .unwrap();
    let res_ok = client.abort_coding_job("job-1").await.unwrap();
    assert!(res_ok);

    let res_not_found = client.abort_coding_job("job-404").await.unwrap();
    assert!(!res_not_found);

    let res_bad = client.abort_coding_job("../traversal").await;
    assert!(matches!(res_bad, Err(HttpError::Request(_))));
}
