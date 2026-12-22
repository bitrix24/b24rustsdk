<?php
// Loopback receiver for synthetic multipart requests. No portal or SDK credentials.
if (PHP_SAPI !== 'cli-server' || $_SERVER['REMOTE_ADDR'] !== '127.0.0.1') {
    http_response_code(403);
    exit;
}
$field = $_POST['fields']['file'] ?? null;
$upload = $_FILES['fields']['tmp_name']['file'] ?? null;
$bytes = is_array($field) && count($field) === 2
    ? base64_decode($field[1], true)
    : null;
header('Content-Type: application/json');
echo json_encode(['result' => [
    'binary' => is_string($upload) && is_uploaded_file($upload),
    'pair' => is_array($field) && ($field[0] ?? null) === 'a.docx',
    'content' => is_string($bytes) && $bytes === file_get_contents('../../target/b24-sdk-fixture.docx'),
]]);
