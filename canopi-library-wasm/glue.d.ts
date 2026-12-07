export default function init(moduleOrPath?: string | URL | Response | BufferSource | WebAssembly.Module): Promise<unknown>
export function slope_window(elevations: Float32Array, width: number, height: number, cellX: number, cellY: number): Float32Array
export function aspect_window(elevations: Float32Array, width: number, height: number, cellX: number, cellY: number): Float32Array
export function frost_pockets_window(elevations: Float32Array, width: number, height: number, radiusCells: number): Float32Array
export function allocate_unique_name(desired: string, existingJson: string): string
export function advise_supported_crs(extentJson: string): string
export function contours_whole_grid(elevations: Float32Array, width: number, height: number, options: Float64Array): string
export function water_flow_whole_grid(elevations: Float32Array, width: number, height: number, options: Float64Array): string
export function catchments_whole_grid(elevations: Float32Array, width: number, height: number, options: Float64Array, outletsXy: Float64Array): string
export const moduleUrl: string
