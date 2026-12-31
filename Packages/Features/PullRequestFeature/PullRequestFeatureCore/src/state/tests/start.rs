use super::*;

#[test]
fn the_start_file_is_selected_for_its_diff_until_someone_chooses() {
    let mut state = open("/files");
    next_batch(&mut state);
    next_batch(&mut state);
    let paths: Vec<_> = (state.files.rows.iter())
        .map(|file| file.path.clone())
        .collect();
    let selected = |state: &State| state.selected.as_ref().unwrap().path.clone();
    assert_eq!(selected(&state), paths[0]);
    state.start_at(&paths[1]);
    assert_eq!((selected(&state), state.navigation), (paths[1].clone(), 0));
    state.focus_file(paths[0].clone());
    state.start_at(&paths[1]);
    assert_eq!(selected(&state), paths[0], "a choice wins");
}
