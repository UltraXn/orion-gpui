//! Regresión QA-3 (falló en RED antes del arreglo de Q3-09).
use orion_os_uia::*;

#[test]
fn red_q3_09_realistic_password_name_not_redacted() {
    let mut root = UiaNode::new("dlg", "Login", "Window");
    let mut group = UiaNode::new("grp", "Credenciales", "Group");
    let mut pwd = UiaNode::new("txt_pwd", "Contraseña", "Edit");
    pwd.is_password = true;
    group.children.push(pwd);
    root.children.push(group);
    root.sanitize_passwords();
    assert_eq!(root.children[0].children[0].name, "[PASSWORD FIELD]");
}
