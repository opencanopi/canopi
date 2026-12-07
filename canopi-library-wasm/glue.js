// The Data library terrain WASM module as the Web build imports it (2.1.3 N5c, 2.1-M151).
// build-wasm.mjs writes the wasm-bindgen glue and .wasm into dist/ (never committed).
export {
  default,
  advise_supported_crs,
  allocate_unique_name,
  aspect_window,
  catchments_whole_grid,
  contours_whole_grid,
  frost_pockets_window,
  slope_window,
  water_flow_whole_grid,
} from './dist/canopi_library_wasm.js';
export { default as moduleUrl } from './dist/canopi_library_wasm_bg.wasm?url';
