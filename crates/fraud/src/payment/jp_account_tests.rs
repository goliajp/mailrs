use super::*;

fn list() -> &'static BankList {
    super::super::banks::listed()
}

fn one(text: &str) -> JpAccount {
    let found = find(text, list());
    assert_eq!(found.len(), 1, "{text}: {found:?}");
    found.into_iter().next().unwrap()
}

#[test]
fn one_written_line_is_an_account() {
    let a = one("お振込先：三菱UFJ銀行 渋谷支店 普通 1234567 カ）ゴリア");
    assert!(a.verified);
    assert_eq!(a.masked, "三菱UFJ銀行 渋谷支店 普通 ****567");
}

#[test]
fn an_invoice_block_with_one_label_per_line_is_an_account() {
    let text = "請求書\n\n【振込先】\n銀行名：三井住友銀行\n支店名：新宿\n口座種別：普通預金\n口座番号：７６５４３２１\n口座名義：ゴリア（カ\n";
    let a = one(text);
    assert!(a.verified);
    assert_eq!(a.masked, "三井住友銀行 新宿 普通 ****321");
}

#[test]
fn a_table_flattened_to_one_cell_per_line_is_an_account() {
    let text = "振込先\n銀行名\n三菱ＵＦＪ銀行\n支店名\n渋谷支店\n口座種別\n当座\n口座番号\n1234567\n口座名義\nゴリア";
    let a = one(text);
    assert!(a.verified);
    assert_eq!(a.masked, "三菱UFJ銀行 渋谷支店 当座 ****567");
}

#[test]
fn branch_numbers_abbreviations_and_full_width_forms_are_read() {
    let a = one("みずほ銀行　店番１２３　（普）１２３４５６７");
    assert_eq!(a.masked, "みずほ銀行 店番123 普通 ****567");
    let a = one("北海道信用金庫 本店営業部 ﾌﾂｳ 7654321");
    assert!(a.verified);
    assert_eq!(a.masked, "北海道信用金庫 本店営業部 普通 ****321");
    let a = one("ゆうちょ銀行 〇一八店 普通預金 1234567");
    assert_eq!(a.masked, "ゆうちょ銀行 〇一八店 普通 ****567");
}

#[test]
fn the_number_may_come_before_the_other_parts() {
    let a = one("口座番号 1234567（普通）三菱UFJ銀行 渋谷支店");
    assert_eq!(a.masked, "三菱UFJ銀行 渋谷支店 普通 ****567");
}

#[test]
fn a_bank_not_on_the_list_is_a_suspected_account() {
    let a = one("ミツビシ銀行 渋谷支店 普通 1234567");
    assert!(!a.verified);
    assert_eq!(a.masked, "ミツビシ銀行 渋谷支店 普通 ****567");
    // an empty list verifies nothing
    let found = find("三菱UFJ銀行 渋谷支店 普通 1234567", &BankList::default());
    assert!(!found[0].verified);
}

#[test]
fn the_same_account_written_twice_ways_is_one_key() {
    let a = one("三菱UFJ銀行 渋谷支店 普通 1234567");
    let b = one("三菱ＵＦＪ銀行\n支店名：渋谷\n普通預金\n１２３４５６７");
    assert_eq!(a.key, b.key, "the bank and the number identify it");
    let c = one("三菱UFJ銀行 渋谷支店 普通 1234568");
    assert_ne!(a.key, c.key);
}

#[test]
fn a_former_name_is_the_bank_it_became_under_the_same_key() {
    let now = one("三菱UFJ銀行 渋谷支店 普通 1234567");
    let then = one("株式会社三菱東京UFJ銀行 渋谷支店 普通 1234567");
    assert!(then.verified);
    assert_eq!(then.key, now.key);
    // the masked form shows the name the letter wrote
    assert_eq!(then.masked, "三菱東京UFJ銀行 渋谷支店 普通 ****567");
}

#[test]
fn verified_and_suspected_keys_meet_only_for_the_same_bank_name() {
    let text = "三菱UFJ銀行 渋谷支店 普通 1234567";
    let verified = one(text);
    // the same bank before it is on the list keys the same, so a list
    // update does not make its accounts read as new
    let unlisted = find(text, &BankList::default()).remove(0);
    assert!(!unlisted.verified);
    assert_eq!(unlisted.key, verified.key);
    // a misspelt bank is a different bank as far as the keys go
    let typo = one("三菱UJF銀行 渋谷支店 普通 1234567");
    assert!(!typo.verified);
    assert_ne!(typo.key, verified.key);
}

#[test]
fn two_accounts_in_one_text_are_both_found() {
    let text =
        "三菱UFJ銀行 渋谷支店 普通 1234567\n\n\n\n\n\n\n\n\n\n\nみずほ銀行 新宿支店 当座 7654321";
    let found = find(text, list());
    assert_eq!(found.len(), 2, "{found:?}");
}

#[test]
fn yucho_symbol_and_number_is_an_account() {
    for text in [
        "ゆうちょ銀行\n記号 10120 番号 12345671",
        "ゆうちょ銀行　記号：１０１２０　番号：１２３４５６７１",
        "郵便局 記号番号 10120-12345671",
    ] {
        let a = one(text);
        assert!(a.verified, "{text}");
        assert_eq!(a.masked, "ゆうちょ銀行 記号10120 ****671", "{text}");
    }
    assert_eq!(
        one("ゆうちょ銀行 記号 10120 番号 12345671").key,
        one("郵便局 記号番号 10120-12345671").key
    );
}

#[test]
fn a_yucho_number_without_yucho_named_is_not_an_account() {
    assert!(find("記号 10120 番号 12345671", list()).is_empty());
    // the symbol starts with 1
    assert!(find("ゆうちょ銀行 記号 20120 番号 12345671", list()).is_empty());
}

#[test]
fn a_part_missing_is_not_an_account() {
    for text in [
        // no account type
        "三菱UFJ銀行 渋谷支店 1234567",
        // no branch
        "三菱UFJ銀行 普通 1234567",
        // no bank
        "渋谷支店 普通 1234567",
        // eight digits
        "三菱UFJ銀行 渋谷支店 普通 12345678",
        // a phone number, a postcode, an amount
        "三菱UFJ銀行 渋谷支店 普通 TEL 03-1234567",
        "三菱UFJ銀行 渋谷支店 普通 〒150-0001",
        "三菱UFJ銀行 渋谷支店 普通 1,234,567円",
        // an order number with no bank anywhere
        "注文番号 1234567 の件、普通便で発送しました",
        // 当 inside a word is not 当座
        "三菱UFJ銀行 渋谷支店 担当 1234567",
    ] {
        assert!(find(text, list()).is_empty(), "{text}");
    }
}

#[test]
fn parts_outside_the_window_do_not_pair() {
    let far = format!(
        "三菱UFJ銀行 渋谷支店 普通 のご案内{}口座番号 1234567",
        "\n".repeat(LINES_BEFORE + 1)
    );
    assert!(find(&far, list()).is_empty());
    let long = format!(
        "三菱UFJ銀行 渋谷支店 普通 {} 1234567",
        "あ".repeat(CHARS_BEFORE)
    );
    assert!(find(&long, list()).is_empty());
}

#[test]
fn the_full_number_never_leaves_in_the_account() {
    let a = one("三菱UFJ銀行 渋谷支店 普通 1234567");
    let shown = format!("{a:?}");
    assert!(!shown.contains("1234567"), "{shown}");
    assert!(shown.contains("****567"));
    let y = one("ゆうちょ銀行 記号 10120 番号 12345671");
    assert!(!format!("{y:?}").contains("12345671"));
}

fn owner(text: &str) -> Option<String> {
    one(text).owner
}

#[test]
fn per_order_numbers_under_one_holder_share_the_owner_key() {
    // a payment service's per-order accounts: another branch and number
    // each order, one bank and one holder
    let a = owner(
        "楽天銀行\n支店名：法人第二十二（722）\n口座種類：普通\n口座番号：1234567\n振込先口座名義：アナザ－レ－ン（カ\n",
    );
    let b = owner(
        "楽天銀行\n支店名：法人第二十五（725）\n口座種類：普通\n口座番号：7654321\n振込先口座名義：アナザ−レ−ン（カ\n",
    );
    assert!(a.is_some());
    assert_eq!(a, b);
}

#[test]
fn written_forms_of_one_holder_key_alike() {
    let base = owner("三菱UFJ銀行 渋谷支店 普通 1234567 口座名義：カ）ゴリア ショウジ");
    for text in [
        "三菱UFJ銀行 渋谷支店 普通 1234567 口座名義：ｶ)ｺﾞﾘｱ ｼｮｳｼﾞ",
        "三菱UFJ銀行 渋谷支店 普通 1234567 口座名義：カ）ゴリアショウジ",
        "三菱UFJ銀行 渋谷支店 普通 1234567 口座名義：カ）ゴリア　シヨウジ",
    ] {
        assert_eq!(owner(text), base, "{text}");
    }
    assert!(base.is_some());
}

#[test]
fn another_holder_or_another_bank_is_another_owner() {
    let base = owner("三菱UFJ銀行 渋谷支店 普通 1234567 口座名義：カ）ゴリア");
    let name = owner("三菱UFJ銀行 渋谷支店 普通 7654321 口座名義：ヤマダ タロウ");
    let bank = owner("みずほ銀行 渋谷支店 普通 7654321 口座名義：カ）ゴリア");
    assert_ne!(base, name);
    assert_ne!(base, bank);
}

#[test]
fn a_holder_in_the_cell_after_its_label_is_read() {
    let inline = owner("みずほ銀行 渋谷支店 普通 1234567\n口座名義 ヤマダ タロウ");
    let below = owner("みずほ銀行 渋谷支店 普通 1234567\n口座名義\nヤマダ タロウ");
    assert!(inline.is_some());
    assert_eq!(inline, below);
}

#[test]
fn no_holder_without_a_label_or_with_an_empty_cell() {
    assert_eq!(owner("三菱UFJ銀行 渋谷支店 普通 1234567"), None);
    // what follows the number is not a kana name
    assert_eq!(
        owner("三菱UFJ銀行 渋谷支店 普通 1234567\nお振込み金額：5,000円"),
        None
    );
    assert_eq!(
        owner("三菱UFJ銀行 渋谷支店 普通 1234567 までお振込みください"),
        None
    );
    // labels of a table whose values are elsewhere
    assert_eq!(
        owner("銀行名 三菱UFJ銀行\n支店名 渋谷支店\n口座種別 普通\n口座番号 1234567\n口座名義\n"),
        None
    );
    assert_eq!(
        owner("口座名義\n銀行名 三菱UFJ銀行\n支店名 渋谷支店\n口座種別 普通\n口座番号 1234567"),
        None
    );
}

#[test]
fn a_holder_rows_below_in_a_flattened_html_table_is_read() {
    // html_text breaks a line where each cell and row opens and closes and
    // keeps the source's indentation: the next row is several raw lines on
    let gap = "\n    \n  \n    \n  \n    \n";
    let table = format!(
        "楽天銀行\n支店名：法人第二十二（722）\n口座種目：普通\n口座番号：1234567{gap}\u{a0}口座名義{gap}アナザ－レ－ン（カ{gap}"
    );
    let plain = owner(
        "楽天銀行\n支店名：法人第二十五（725）\n口座種類：普通\n口座番号：7654321\n振込先口座名義：アナザ−レ−ン（カ\n",
    );
    assert!(plain.is_some());
    assert_eq!(owner(&table), plain);
}

#[test]
fn a_kana_name_right_after_the_number_is_the_holder() {
    // a shop's own order mail: no label, the holder on the next line
    let next_line = owner(
        "楽天銀行\n法人第二十二支店（支店コード722）\n普通\u{3000}1234567\nアナザ−レ−ン（カ\n\nお振込み金額：5,000円",
    );
    let labelled = owner(
        "楽天銀行\n支店名：法人第二十五（725）\n口座種類：普通\n口座番号：7654321\n振込先口座名義：アナザ－レ－ン（カ\n",
    );
    assert!(next_line.is_some());
    assert_eq!(next_line, labelled);
    let same_line = owner("三菱UFJ銀行 渋谷支店 普通 1234567 ｶ)ｺﾞﾘｱ");
    let label = owner("三菱UFJ銀行 渋谷支店 普通 7654321 口座名義：カ）ゴリア");
    assert!(same_line.is_some());
    assert_eq!(same_line, label);
}

/// The price of folding small kana: holders that differ only by one key
/// alike at one bank.
#[test]
fn holders_differing_only_by_a_small_kana_key_alike() {
    let a = owner("三菱UFJ銀行 渋谷支店 普通 1234567 口座名義：キツタ ハナコ");
    let b = owner("三菱UFJ銀行 渋谷支店 普通 7654321 口座名義：キッタ ハナコ");
    assert!(a.is_some());
    assert_eq!(a, b);
}
