//! parsers：csv/docx 解析文本正确 / 白名单外后缀报错 / stub 报错
//!
//! xlsx / pdf 需二进制 fixture（src/shared/parser/fixtures/），fixture 不存在则跳过。

use std::path::PathBuf;

use crate::shared::parser::parse_file;
use crate::shared::workspace_fs::WorkspaceFs;

fn temp_ws(tag: &str) -> (PathBuf, WorkspaceFs) {
    let root = std::env::temp_dir().join(format!("fde-parser-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("创建临时目录");
    (root.clone(), WorkspaceFs::from_project_root(root))
}

#[tokio::test]
async fn csv_parses_rows() {
    let (root, ws) = temp_ws("csv");
    ws.prepare().await.expect("prepare");
    ws.write("uploads/a.csv", "名称,数量\n苹果,3\n香蕉,5\n".as_bytes())
        .await
        .expect("写 csv");

    let doc = parse_file(&ws, "uploads/a.csv")
        .await
        .expect("csv 应解析成功");
    assert!(doc.text.contains("苹果"), "文本应含表体: {}", doc.text);
    assert!(doc.text.contains("5"), "文本应含数值行: {}", doc.text);
    assert_eq!(doc.meta["format"], "csv");

    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn docx_parses_text() {
    let (root, ws) = temp_ws("docx");
    ws.prepare().await.expect("prepare");

    // 用 zip 构造最小 docx（只含 word/document.xml，解析器只读该条目）
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer
            .start_file("word/document.xml", opts)
            .expect("start_file");
        std::io::Write::write_all(
            &mut writer,
            "<w:document><w:body><w:p><w:r><w:t>需求清单</w:t></w:r></w:p><w:p><w:r><w:t>库存管理</w:t></w:r></w:p></w:body></w:document>".as_bytes(),
        )
        .expect("写 document.xml");
        writer.finish().expect("finish");
    }
    ws.write("uploads/b.docx", buf.get_ref())
        .await
        .expect("写 docx");

    let doc = parse_file(&ws, "uploads/b.docx")
        .await
        .expect("docx 应解析成功");
    assert!(
        doc.text.contains("需求清单"),
        "应提取 w:t 文本: {}",
        doc.text
    );
    assert!(
        doc.text.contains("库存管理"),
        "应提取第二段文本: {}",
        doc.text
    );

    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn xlsx_parses_when_fixture_present() {
    // 可选 fixture：docs/plans 同级 fixtures 目录或环境指定，缺省跳过
    let Some(fx) = find_fixture("sample.xlsx") else {
        eprintln!("跳过 xlsx 解析：无 sample.xlsx fixture");
        return;
    };
    let (root, ws) = temp_ws("xlsx");
    ws.prepare().await.expect("prepare");
    let bytes = std::fs::read(&fx).expect("读 fixture");
    ws.write("uploads/sample.xlsx", &bytes)
        .await
        .expect("写 xlsx");
    let doc = parse_file(&ws, "uploads/sample.xlsx")
        .await
        .expect("xlsx 应解析成功");
    assert!(!doc.text.trim().is_empty(), "xlsx 文本不应为空");
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn pdf_parses_when_fixture_present() {
    let Some(fx) = find_fixture("sample.pdf") else {
        eprintln!("跳过 pdf 解析：无 sample.pdf fixture");
        return;
    };
    let (root, ws) = temp_ws("pdf");
    ws.prepare().await.expect("prepare");
    let bytes = std::fs::read(&fx).expect("读 fixture");
    ws.write("uploads/sample.pdf", &bytes)
        .await
        .expect("写 pdf");
    let doc = parse_file(&ws, "uploads/sample.pdf")
        .await
        .expect("pdf 应解析成功");
    assert!(!doc.text.trim().is_empty(), "pdf 文本不应为空");
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn unsupported_suffix_and_stubs_error() {
    let (root, ws) = temp_ws("misc");
    ws.prepare().await.expect("prepare");
    ws.write("uploads/app.exe", b"MZ").await.expect("写 exe");

    // 白名单外后缀：明确报错，不 fallback
    let err = parse_file(&ws, "uploads/app.exe").await;
    assert!(err.is_err(), "白名单外后缀应报错");
    assert!(
        err.unwrap_err().to_string().contains("不支持"),
        "报错应说明白名单外"
    );

    // 无后缀
    ws.write("uploads/noext", b"x").await.expect("写无后缀文件");
    assert!(parse_file(&ws, "uploads/noext").await.is_err());

    // OCR / 转写 stub：接口冻结，明确"后续阶段接入"
    ws.write("uploads/scan.png", b"png").await.expect("写 png");
    let ocr_err = parse_file(&ws, "uploads/scan.png").await.unwrap_err();
    assert!(ocr_err.to_string().contains("后续阶段"));
    ws.write("uploads/talk.mp3", b"id3").await.expect("写 mp3");
    let tr_err = parse_file(&ws, "uploads/talk.mp3").await.unwrap_err();
    assert!(tr_err.to_string().contains("后续阶段"));

    std::fs::remove_dir_all(&root).ok();
}

/// 在候选位置查找 fixture
fn find_fixture(name: &str) -> Option<PathBuf> {
    let candidates = [
        std::path::PathBuf::from("src/shared/parser/fixtures").join(name),
        std::path::PathBuf::from("docs/fixtures").join(name),
    ];
    candidates.into_iter().find(|p| p.exists())
}
