use jiff::Timestamp;
use masto::api_types::{Account, Id, Notification, PostStatus, Status};
use masto::{MastoClient, Visibility};
use wiremock::matchers::{
    body_bytes, body_json_schema, header, header_exists, method, path, query_param,
};
use wiremock::{Match, Mock, MockServer, ResponseTemplate};

fn mock_notifications() -> Vec<Notification> {
    let account = Account {
        acct: "@twir@masto.test".into(),
    };
    vec![Notification {
        id: Id::from(4132783),
        created_at: Timestamp::from_second(1796507498).unwrap(),
        account: account.clone(),
        status: Status {
            id: Id::from(324842390432),
            created_at: Timestamp::from_second(1796507499).unwrap(),
            account,
            url: Some("https://masto.test/324842390432".parse().unwrap()),
            content: "<p>Hello, world!</p>".into(),
            visibility: Visibility::Public,
            favourited: Some(false),
        },
    }]
}

fn mock_status(favourited: bool) -> Status {
    Status {
        id: Id::from(438904324243),
        created_at: Timestamp::from_second(1796507500).unwrap(),
        account: Account {
            acct: "@twir@masto.test".into(),
        },
        url: Some("https://masto.test/438904324243".parse().unwrap()),
        content: "<p>Hello, world!</p>".into(),
        visibility: Visibility::Public,
        favourited: Some(favourited),
    }
}

#[tokio::test]
async fn test_with_mock_server() {
    let mock_server = MockServer::start().await;

    // Test the GET verify_credentials endpoint.

    Mock::given(method("GET"))
        .and(header("Authorization", "Bearer mock-token"))
        .and(path("/mock/api/v1/apps/verify_credentials"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&mock_server)
        .await;

    let mut server_url = mock_server.uri();
    server_url.push_str("/mock/");

    let masto = MastoClient::new(server_url, "mock-token").unwrap();

    masto.verify_credentials().await.unwrap();

    // Test the GET notifications endpoint.

    let notifications_template = ResponseTemplate::new(200).set_body_json(mock_notifications());

    Mock::given(method("GET"))
        .and(header("Authorization", "Bearer mock-token"))
        .and(path("/mock/api/v1/notifications"))
        .and(query_param("limit", "3"))
        .and(query_param("types[]", "mention"))
        .and(query_param("min_id", "42"))
        .respond_with(notifications_template)
        .mount(&mock_server)
        .await;

    let mentions = masto.get_mentions(3, Some(Id::from(42))).await.unwrap();
    assert_eq!(mentions.len(), 1);
    assert_eq!(&mentions[0].content, "Hello, world!\n");

    // Test the POST statuses endpoint.

    struct StatusMatcher(&'static str);

    impl Match for StatusMatcher {
        fn matches(&self, request: &wiremock::Request) -> bool {
            let post: PostStatus = serde_json::from_slice(&request.body).unwrap();

            // matcher succeeds if the posted status message is what we expected
            post.status.as_ref() == self.0
        }
    }

    let post_status_template = ResponseTemplate::new(200).set_body_json(mock_status(false));

    Mock::given(method("POST"))
        .and(header("Authorization", "Bearer mock-token"))
        .and(header_exists("Idempotency-Key"))
        .and(path("/mock/api/v1/statuses"))
        .and(body_json_schema::<PostStatus>)
        .and(StatusMatcher(":)"))
        .respond_with(post_status_template)
        .mount(&mock_server)
        .await;

    let status = masto
        .create_status(":)", Visibility::Public, "test")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(status.id, Id::from(438904324243));
    assert_eq!(
        status.url.unwrap().as_str(),
        "https://masto.test/438904324243"
    );

    // Test the POST status favourite endpoint

    let status_template = ResponseTemplate::new(200).set_body_json(mock_status(true));

    Mock::given(method("POST"))
        .and(header("Authorization", "Bearer mock-token"))
        .and(path("/mock/api/v1/statuses/438904324243/favourite"))
        .and(body_bytes([]))
        .respond_with(status_template.clone())
        .mount(&mock_server)
        .await;

    masto
        .favourite_status(Id::from(438904324243), true)
        .await
        .unwrap();

    // Test the GET status endpoint

    Mock::given(method("GET"))
        .and(header("Authorization", "Bearer mock-token"))
        .and(path("/mock/api/v1/statuses/438904324243"))
        .respond_with(status_template)
        .mount(&mock_server)
        .await;

    let status = masto.get_status(Id::from(438904324243)).await.unwrap();
    assert_eq!(status.id, Id::from(438904324243));
    assert_eq!(status.favourited, Some(true));

    let status_template = ResponseTemplate::new(200).set_body_json(mock_status(true));

    Mock::given(method("POST"))
        .and(header("Authorization", "Bearer mock-token"))
        .and(path("/mock/api/v1/statuses/438904324243/unfavourite"))
        .and(body_bytes([]))
        .respond_with(status_template)
        .mount(&mock_server)
        .await;

    masto
        .favourite_status(Id::from(438904324243), false)
        .await
        .unwrap();

    // Test a POST that replies with an interesting error.

    let oops_error = masto::api_types::Error {
        error: "oops".into(),
        error_description: Some("bad thing".into()),
    };
    let oops_template = ResponseTemplate::new(400).set_body_json(oops_error);

    Mock::given(method("POST"))
        .and(header("Authorization", "Bearer mock-token"))
        .and(path("/mock/api/v1/statuses/OOPS/favourite"))
        .respond_with(oops_template)
        .mount(&mock_server)
        .await;

    let err = masto
        .favourite_status(Id("OOPS".into()), true)
        .await
        .unwrap_err();
    let err_string = format!("{err:#}");
    assert!(
        err_string.starts_with("oops: bad thing: HTTP status client error (400 Bad Request)"),
        "unexpected error: {err_string:?}"
    );
}
