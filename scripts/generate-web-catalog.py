#!/usr/bin/env python3
"""Generate reduced Web Edition Species Catalog assets.

The primary Species rows are emitted as GZIP-compressed Parquet shards that
DuckDB-WASM can query with read_parquet(). Keeping generation in the Python
standard library avoids a native DuckDB or PyArrow dependency in the repository
while still producing DuckDB-queryable static assets for the browser adapter.
"""

import argparse
from dataclasses import dataclass
import hashlib
import json
import os
import shutil
import sqlite3
import stat
import sys
import tempfile
import zlib
from pathlib import Path
from typing import Any

SCRIPT_DIR = Path(__file__).parent
REPO_ROOT = SCRIPT_DIR.parent
if str(REPO_ROOT) not in sys.path:
    sys.path.insert(0, str(REPO_ROOT))

from scripts import species_catalog_contract as storage_contract
from scripts import web_catalog_artifact_contract as artifact_contract
from scripts.species_search_normalization import (
    common_name_tokens,
    normalize_search_name,
)

DEFAULT_EXPORTS_DIR = Path.home() / "projects/canopi-data/data/exports"
DEFAULT_OUTPUT_DIR = REPO_ROOT / "desktop/web/catalog-input"

ARTIFACT_PLAN = artifact_contract.compile_web_catalog_artifact()
CLOUDFLARE_PAGES_MAX_ASSET_BYTES = ARTIFACT_PLAN.maximum_asset_bytes


@dataclass(frozen=True)
class OutputDestinationAdmission:
    identity: tuple[int, int, int] | None
    publication_mode: int | None

_WEB_PROJECTION = storage_contract.project(storage_contract.ProjectionTarget.WEB_CATALOG)
assert isinstance(_WEB_PROJECTION, storage_contract.WebCatalogProjection)

WEB_STORAGE_USES = (
    storage_contract.WebStorageUse("species", tuple(c.name for c in _WEB_PROJECTION.species_columns)),
    storage_contract.WebStorageUse("species_common_names", ("species_id", "language", "common_name", "is_primary", "display_order")),
    storage_contract.WebStorageUse("species_images", ("id", "species_id", "url", "sort_order", "source")),
    storage_contract.WebStorageUse("species_climate_zones", ("species_id", "climate_zone")),
    storage_contract.WebStorageUse("species_uses", ("species_id", "use_category", "use_description", "glossary_description")),
    storage_contract.WebStorageUse("translated_values", ("field_name", "value_en", "value_fr", "value_es", "value_pt", "value_it", "value_zh", "value_de", "value_ja", "value_ko", "value_nl", "value_ru")),
)

_SPECIES_BASE_FIELDS = {
    "id": "required_text", "slug": "required_text", "canonical_name": "required_text",
    "common_name": "nullable_text", "normalized_canonical_name": "required_text",
    "normalized_common_name": "nullable_text", "climate_zones": "json_text_array",
    "habit": "nullable_text", "growth_form": "nullable_text", "life_cycles": "json_text_array",
    "uses": "nullable_text", "browse_score": "nullable_integer_text", "locale_count": "integer_text",
}

PROJECTED_ROW_CAPABILITIES = {
    artifact_contract.ArtifactTable.SPECIES: {
        **{f.name: f.logical_type for f in ARTIFACT_PLAN.table_plan(artifact_contract.ArtifactTable.SPECIES).fields},
        **_SPECIES_BASE_FIELDS,
    },
    artifact_contract.ArtifactTable.NAMES: {
        "species_id": "required_text", "language": "required_text", "common_name": "required_text",
        "normalized_name": "required_text", "is_primary": "boolean_text", "display_order": "integer_text",
    },
    artifact_contract.ArtifactTable.IMAGES: {
        "species_id": "required_text", "url": "required_text", "source": "nullable_text",
        "source_page_url": "nullable_text", "credit": "nullable_text", "license": "nullable_text",
    },
}


class AssetSizeError(RuntimeError):
    pass


class ArtifactProjectionError(RuntimeError):
    def __init__(self, violations: list[str]):
        self.violations = tuple(violations)
        details = "\n".join(f"- {violation}" for violation in violations)
        super().__init__(
            f"Web Catalog row projectors have {len(violations)} "
            f"contract violation(s):\n{details}"
        )


def validate_artifact_projection(
    plan: artifact_contract.WebCatalogArtifactPlan,
) -> None:
    violations: list[str] = []
    for table_plan in plan.tables:
        contracted = set(table_plan.field_names)
        capabilities = PROJECTED_ROW_CAPABILITIES[table_plan.table]
        producible = set(capabilities)
        missing = sorted(contracted - producible)
        if missing:
            violations.append(
                f"tables.{table_plan.table.value}.fields: {missing!r} "
                "cannot derive from the generator row projector"
            )
        extra = sorted(producible - contracted)
        if extra:
            violations.append(
                f"tables.{table_plan.table.value}.fields: generator derives "
                f"uncontracted fields {extra!r}"
            )
        for field in table_plan.fields:
            supported_logical_type = capabilities.get(field.name)
            if (
                supported_logical_type is not None
                and supported_logical_type != field.logical_type
            ):
                violations.append(
                    f"tables.{table_plan.table.value}.fields.{field.name}: "
                    f"generator supports {supported_logical_type!r}, but the "
                    f"contract requires {field.logical_type!r}"
                )
    if violations:
        raise ArtifactProjectionError(violations)


def generate_web_catalog(
    export_path: Path | None = None,
    output_dir: Path | None = None,
    *,
    species_shard_count: int = 1,
    image_shard_count: int = 1,
    max_asset_bytes: int = CLOUDFLARE_PAGES_MAX_ASSET_BYTES,
) -> dict[str, Any]:
    export_path = export_path or find_latest_export(DEFAULT_EXPORTS_DIR)
    output_dir = output_dir or DEFAULT_OUTPUT_DIR
    if species_shard_count < 1 or image_shard_count < 1:
        raise ValueError("Shard counts must be positive.")
    if output_would_replace_export(export_path, output_dir):
        raise ValueError(
            "The Web Catalog output directory must not contain the export database."
        )

    artifact_plan = ARTIFACT_PLAN
    validate_artifact_projection(artifact_plan)
    artifact_plan.table_plan(
        artifact_contract.ArtifactTable.SPECIES
    ).indexed_asset_paths(species_shard_count)
    artifact_plan.table_plan(
        artifact_contract.ArtifactTable.IMAGES
    ).indexed_asset_paths(image_shard_count)

    projection = storage_contract.project(
        storage_contract.ProjectionTarget.WEB_CATALOG
    )
    assert isinstance(projection, storage_contract.WebCatalogProjection)
    storage_contract.validate_web_catalog_behavior(
        projection,
        emitted_species_fields=artifact_plan.field_names(
            artifact_contract.ArtifactTable.SPECIES
        ),
        filters=tuple(
            storage_contract.WebFilterUse(
                filter_definition.key,
                filter_definition.columns,
            )
            for filter_definition in artifact_plan.supported_filters
        ),
        storage_uses=WEB_STORAGE_USES,
    )
    verification = storage_contract.verify_database(
        storage_contract.DatabaseProfile.WEB_EXPORT,
        export_path,
    )
    destination_admission = validate_output_destination(output_dir)

    staging_dir, publication_mode = create_staging_output_dir(
        output_dir,
        destination_admission,
    )
    try:
        conn = sqlite3.connect(export_path)
        conn.row_factory = sqlite3.Row
        try:
            climate_zones = load_climate_zones(conn)
            species_uses = load_species_uses(conn)

            species_assets = write_species_assets(
                conn,
                staging_dir,
                climate_zones,
                species_uses=species_uses,
                source_columns=projection.species_columns,
                table_plan=artifact_plan.table_plan(
                    artifact_contract.ArtifactTable.SPECIES
                ),
                shard_count=species_shard_count,
            )
            name_assets = write_name_assets(
                conn,
                staging_dir,
                locales=artifact_plan.locales,
                table_plan=artifact_plan.table_plan(
                    artifact_contract.ArtifactTable.NAMES
                ),
            )
            image_assets = write_image_assets(
                conn,
                staging_dir,
                table_plan=artifact_plan.table_plan(
                    artifact_contract.ArtifactTable.IMAGES
                ),
                shard_count=image_shard_count,
            )
            write_glossary_asset(conn, staging_dir, locales=artifact_plan.locales)

            manifest = artifact_plan.build_manifest(
                source=artifact_contract.ArtifactSource(
                    export_file=export_path.name,
                    export_schema_version=verification.observed_schema_version,
                    storage_contract_fingerprint=projection.fingerprint,
                ),
                assets=artifact_contract.ArtifactAssets(
                    species=tuple(species_assets),
                    names=tuple(name_assets.items()),
                    images=tuple(image_assets),
                ),
                max_asset_bytes=max_asset_bytes,
            )
            write_json(staging_dir / "manifest.json", manifest)
            assert_asset_sizes(staging_dir, max_asset_bytes=max_asset_bytes)
        finally:
            conn.close()

        staging_dir.chmod(publication_mode)
        publish_output_dir(staging_dir, output_dir, destination_admission)
        return manifest
    finally:
        remove_path_if_present(staging_dir)


def find_latest_export(exports_dir: Path) -> Path:
    db_files = sorted(exports_dir.glob("canopi-export-*.db"), reverse=True)
    if not db_files:
        raise FileNotFoundError(f"No canopi-export-*.db files found in {exports_dir}")
    return db_files[0]


def output_would_replace_export(export_path: Path, output_dir: Path) -> bool:
    """Return whether publishing the output could replace or delete the export."""
    resolved_export = export_path.resolve()
    resolved_output = output_dir.resolve()
    if resolved_export == resolved_output or resolved_output in resolved_export.parents:
        return True
    try:
        return export_path.samefile(output_dir)
    except OSError:
        return False


def validate_output_destination(output_dir: Path) -> OutputDestinationAdmission:
    """Refuse to replace a nonempty directory the generator does not own."""
    try:
        metadata = output_dir.stat(follow_symlinks=False)
    except FileNotFoundError:
        return OutputDestinationAdmission(identity=None, publication_mode=None)
    if not stat.S_ISDIR(metadata.st_mode):
        raise ValueError(
            f"Web Catalog output '{output_dir}' is not a generator-owned catalog."
        )
    children = {child.name for child in output_dir.iterdir()}
    if not children:
        return output_destination_admission(metadata)
    manifest_path = output_dir / "manifest.json"
    try:
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        manifest = None
    if (
        isinstance(manifest, dict)
        and manifest.get("generated_by") == ARTIFACT_PLAN.generated_by
    ):
        return output_destination_admission(metadata)
    raise ValueError(
        f"Web Catalog output '{output_dir}' is not a generator-owned catalog."
    )


def output_destination_admission(
    metadata: os.stat_result,
) -> OutputDestinationAdmission:
    return OutputDestinationAdmission(
        identity=(metadata.st_dev, metadata.st_ino, metadata.st_ctime_ns),
        publication_mode=stat.S_IMODE(metadata.st_mode),
    )


def create_staging_output_dir(
    output_dir: Path,
    destination_admission: OutputDestinationAdmission,
) -> tuple[Path, int]:
    output_dir.parent.mkdir(parents=True, exist_ok=True)
    publication_mode = destination_admission.publication_mode
    staging_dir = Path(
        tempfile.mkdtemp(
            prefix=f".{output_dir.name}.staging-",
            dir=output_dir.parent,
        )
    )
    if publication_mode is None:
        current_umask = os.umask(0)
        os.umask(current_umask)
        publication_mode = 0o777 & ~current_umask
    staging_dir.chmod(publication_mode | 0o700)
    return staging_dir, publication_mode


def publish_output_dir(
    staging_dir: Path,
    output_dir: Path,
    destination_admission: OutputDestinationAdmission,
) -> None:
    try:
        current_admission = validate_output_destination(output_dir)
    except ValueError as error:
        raise ValueError(
            f"Web Catalog output '{output_dir}' changed during generation: {error}"
        ) from error
    if current_admission != destination_admission:
        raise ValueError(
            f"Web Catalog output '{output_dir}' changed during generation; "
            "refusing to replace it."
        )

    backup_candidate = Path(
        tempfile.mkdtemp(
            prefix=f".{output_dir.name}.backup-",
            dir=output_dir.parent,
        )
    )
    backup_candidate.rmdir()
    try:
        os.replace(output_dir, backup_candidate)
    except FileNotFoundError:
        backup_dir = None
    else:
        backup_dir = backup_candidate

    captured_admission: OutputDestinationAdmission | None = None
    if backup_dir is not None:
        try:
            captured_admission = validate_output_destination(backup_dir)
        except ValueError:
            captured_admission = None

    if not captured_destination_matches(
        destination_admission,
        captured_admission,
        captured_path_exists=backup_dir is not None,
    ):
        if backup_dir is not None:
            restore_captured_destination(backup_dir, output_dir)
        raise ValueError(
            f"Web Catalog output '{output_dir}' changed during publication; "
            "the replacement was preserved and publication was refused."
        )

    try:
        os.replace(staging_dir, output_dir)
    except BaseException:
        if backup_dir is not None:
            restore_captured_destination(backup_dir, output_dir)
        raise
    else:
        if backup_dir is not None:
            remove_path_if_present(backup_dir)


def captured_destination_matches(
    admitted: OutputDestinationAdmission,
    captured: OutputDestinationAdmission | None,
    *,
    captured_path_exists: bool,
) -> bool:
    if not captured_path_exists:
        return admitted.identity is None
    if admitted.identity is None or captured is None or captured.identity is None:
        return False
    return (
        admitted.identity[:2] == captured.identity[:2]
        and admitted.publication_mode == captured.publication_mode
    )


def restore_captured_destination(backup_dir: Path, output_dir: Path) -> None:
    if output_dir.exists() or output_dir.is_symlink():
        raise RuntimeError(
            f"Refusing to overwrite '{output_dir}' while restoring a captured "
            f"catalog; the prior catalog remains at '{backup_dir}'."
        )
    os.replace(backup_dir, output_dir)


def remove_path_if_present(path: Path) -> None:
    if path.is_dir() and not path.is_symlink():
        path.chmod(stat.S_IMODE(path.stat().st_mode) | 0o700)
        for current_root, directories, files in os.walk(path):
            current = Path(current_root)
            current.chmod(stat.S_IMODE(current.stat().st_mode) | 0o700)
            for directory in directories:
                child = current / directory
                if not child.is_symlink():
                    child.chmod(stat.S_IMODE(child.stat().st_mode) | 0o700)
            for filename in files:
                child = current / filename
                if not child.is_symlink():
                    child.chmod(stat.S_IMODE(child.stat().st_mode) | 0o600)
        shutil.rmtree(path)
    elif path.exists() or path.is_symlink():
        path.unlink()


def write_species_assets(
    conn: sqlite3.Connection, output_dir: Path, climate_zones: dict[str, list[str]], *,
    species_uses: dict[str, list[dict[str, Any]]],
    source_columns: tuple[storage_contract.StorageColumn, ...],
    table_plan: artifact_contract.ArtifactTablePlan, shard_count: int,
) -> list[artifact_contract.ArtifactAsset]:
    output_paths = tuple(output_dir / path for path in table_plan.indexed_asset_paths(shard_count))
    for parent in {path.parent for path in output_paths}: parent.mkdir(parents=True, exist_ok=True)
    shards: list[list[dict[str, Any]]] = [[] for _ in range(shard_count)]
    species_columns = table_columns(conn, "species")
    locale_counts = {str(r["species_id"]): int(r["cnt"]) for r in conn.execute("SELECT species_id, COUNT(DISTINCT language) AS cnt FROM species_common_names GROUP BY species_id")} if table_exists(conn, "species_common_names") else {}
    select_sql = ", ".join(select_expr(species_columns, c.name) for c in source_columns)
    detail_fields = [f for f in table_plan.fields if f.name not in _SPECIES_BASE_FIELDS]
    for row in conn.execute(f"SELECT {select_sql} FROM species ORDER BY canonical_name, id"):
        species_id = row["id"]
        uses_list = species_uses.get(species_id)
        raw_payload: dict[str, Any] = {
            "id": species_id, "slug": row["slug"], "canonical_name": row["canonical_name"],
            "common_name": row["common_name"],
            "normalized_canonical_name": normalize_search_name(row["canonical_name"] or ""),
            "normalized_common_name": normalize_search_name(row["common_name"]) if row["common_name"] else None,
            "climate_zones": climate_zones.get(species_id) or parse_list_field(row["climate_zones"]),
            "habit": row["habit"],
            "growth_form": first_present(row["growth_form_type"], row["growth_form_shape"], row["growth_habit"]),
            "life_cycles": life_cycles_from_flags(row["is_annual"], row["is_biennial"], row["is_perennial"]),
            "uses": json.dumps(uses_list, ensure_ascii=False, separators=(",", ":")) if uses_list else None,
            "browse_score": compute_browse_score(row),
            "locale_count": locale_counts.get(species_id, 0),
        }
        for field in detail_fields:
            raw_payload[field.name] = coerce_logical_value(row[field.name], field.logical_type)
        shards[shard_index(species_id, shard_count)].append(table_plan.admit_row(raw_payload, path=f"species[{species_id!r}]"))
    for path, shard_rows in zip(output_paths, shards, strict=True):
        write_simple_parquet(path, list(table_plan.field_names), shard_rows)
    return [asset_entry(output_dir, path) for path in output_paths]


def write_name_assets(
    conn: sqlite3.Connection,
    output_dir: Path,
    *,
    locales: tuple[str, ...],
    table_plan: artifact_contract.ArtifactTablePlan,
) -> dict[str, artifact_contract.ArtifactAsset]:
    assets: dict[str, artifact_contract.ArtifactAsset] = {}
    has_common_names = table_exists(conn, "species_common_names")
    for locale in locales:
        path = output_dir / table_plan.locale_asset_path(locale)
        path.parent.mkdir(parents=True, exist_ok=True)
        locale_rows = []
        if has_common_names:
            rows = conn.execute(
                """
                SELECT scn.species_id,
                       scn.language,
                       scn.common_name,
                       COALESCE(scn.is_primary, 0) AS is_primary,
                       scn.display_order
                FROM species_common_names scn
                JOIN species s ON s.id = scn.species_id
                WHERE scn.language = ?
                  AND scn.common_name != s.canonical_name
                ORDER BY scn.species_id, scn.display_order,
                         scn.is_primary DESC,
                         LENGTH(scn.common_name), scn.common_name
                """,
                (locale,),
            )
            for row in rows:
                normalized_name = normalize_search_name(row["common_name"] or "")
                if locale == "ja": normalized_name = "".join(chr(ord(c) - 0x60) if 0x30A1 <= ord(c) <= 0x30F6 else c for c in normalized_name)
                if not normalized_name: continue
                locale_rows.append(table_plan.admit_row({
                    "species_id": row["species_id"], "language": row["language"], "common_name": row["common_name"],
                    "normalized_name": normalized_name, "is_primary": bool(row["is_primary"]), "display_order": int(row["display_order"] or 0),
                }, path=f"names.{locale}[{len(locale_rows)}]"))
        write_simple_parquet(path, list(table_plan.field_names), locale_rows)
        assets[locale] = asset_entry(output_dir, path)
    return assets


def write_image_assets(
    conn: sqlite3.Connection,
    output_dir: Path,
    *,
    table_plan: artifact_contract.ArtifactTablePlan,
    shard_count: int,
) -> list[artifact_contract.ArtifactAsset]:
    relative_paths = table_plan.indexed_asset_paths(shard_count)
    output_paths = tuple(output_dir / path for path in relative_paths)
    for parent in {path.parent for path in output_paths}:
        parent.mkdir(parents=True, exist_ok=True)
    shards: list[list[dict[str, Any]]] = [[] for _ in range(shard_count)]
    species_with_images: set[str] = set()
    if table_exists(conn, "species_images"):
        image_columns = table_columns(conn, "species_images")
        opt = ", ".join(c if c in image_columns else f"NULL AS {c}" for c in ("source", "source_page_url", "credit", "license"))
        for row in conn.execute(f"SELECT species_id, url, {opt} FROM species_images WHERE url IS NOT NULL AND url != '' ORDER BY species_id, sort_order, id"):
            species_id = row["species_id"]
            if species_id in species_with_images: continue
            species_with_images.add(species_id)
            append_image_row(shards, species_id, normalize_commons_url(row["url"]), row["source"], shard_count, table_plan, source_page_url=row["source_page_url"], credit=row["credit"], license_name=row["license"])

    species_columns = table_columns(conn, "species")
    if "image_urls" in species_columns:
        rows = conn.execute(
            """
            SELECT id, image_urls
            FROM species
            WHERE image_urls IS NOT NULL AND image_urls != ''
            ORDER BY id
            """
        )
        for row in rows:
            species_id = row["id"]
            if species_id in species_with_images:
                continue
            urls = parse_list_field(row["image_urls"])
            if not urls:
                continue
            species_with_images.add(species_id)
            append_image_row(
                shards,
                species_id,
                normalize_commons_url(urls[0]),
                None,
                shard_count,
                table_plan,
            )

    for path, shard_rows in zip(output_paths, shards, strict=True):
        write_simple_parquet(
            path,
            list(table_plan.field_names),
            shard_rows,
        )
    return [asset_entry(output_dir, path) for path in output_paths]


def append_image_row(
    shards: list[list[dict[str, Any]]],
    species_id: str,
    url: str,
    source: str | None,
    shard_count: int,
    table_plan: artifact_contract.ArtifactTablePlan,
    *,
    source_page_url: str | None = None,
    credit: str | None = None,
    license_name: str | None = None,
) -> None:
    payload = table_plan.admit_row(
        {
            "species_id": species_id,
            "url": url,
            "source": source,
            "source_page_url": source_page_url,
            "credit": credit,
            "license": license_name,
        },
        path=f"images[{species_id!r}]",
    )
    shards[shard_index(species_id, shard_count)].append(payload)


def normalize_commons_url(url: str) -> str:
    return "https://commons.wikimedia.org/" + url[29:] if url.startswith("http://commons.wikimedia.org/") else url


def coerce_logical_value(value: Any, logical_type: str) -> Any:
    if value is None: return None
    if logical_type == "nullable_boolean_text": return value if isinstance(value, bool) else bool(int(value))
    if logical_type == "nullable_integer_text": return int(value)
    if logical_type == "nullable_number_text": return float(value)
    return str(value)


def compute_browse_score(row: sqlite3.Row) -> int | None:
    vals = (row["edibility_rating"], row["other_uses_rating"], row["medicinal_rating"])
    if all(v is None for v in vals): return None
    e, o, m = (int(v) if v is not None else 0 for v in vals)
    return e * 36 + o * 6 + m


def load_species_uses(conn: sqlite3.Connection) -> dict[str, list[dict[str, Any]]]:
    if not table_exists(conn, "species_uses"): return {}
    uses: dict[str, list[dict[str, Any]]] = {}
    for row in conn.execute("SELECT species_id, use_category, use_description, glossary_description FROM species_uses ORDER BY species_id, use_category, use_description"):
        entry: dict[str, Any] = {"use_category": row["use_category"], "use_description": row["use_description"]}
        if row["glossary_description"]: entry["glossary_description"] = row["glossary_description"]
        uses.setdefault(row["species_id"], []).append(entry)
    return uses


def write_glossary_asset(conn: sqlite3.Connection, output_dir: Path, *, locales: tuple[str, ...]) -> None:
    if not table_exists(conn, "translated_values"): return
    cols = table_columns(conn, "translated_values")
    select_cols = ["field_name", *(f"value_{loc}" for loc in locales if f"value_{loc}" in cols)]
    rows = [{col: row[col] for col in select_cols} for row in conn.execute(f"SELECT {', '.join(select_cols)} FROM translated_values ORDER BY field_name, value_en")]
    path = output_dir / "glossary" / "translated-values.parquet"
    path.parent.mkdir(parents=True, exist_ok=True)
    write_simple_parquet(path, select_cols, rows)


def load_climate_zones(conn: sqlite3.Connection) -> dict[str, list[str]]:
    if not table_exists(conn, "species_climate_zones"):
        return {}
    zones: dict[str, set[str]] = {}
    rows = conn.execute(
        """
        SELECT species_id, climate_zone
        FROM species_climate_zones
        WHERE climate_zone IS NOT NULL AND climate_zone != ''
        ORDER BY species_id, climate_zone
        """
    )
    for row in rows:
        zones.setdefault(row["species_id"], set()).add(row["climate_zone"])
    return {species_id: sorted(values) for species_id, values in zones.items()}


def assert_asset_sizes(output_dir: Path, *, max_asset_bytes: int) -> None:
    oversized = [
        (path, path.stat().st_size)
        for path in sorted(output_dir.rglob("*"))
        if path.is_file() and path.stat().st_size > max_asset_bytes
    ]
    if oversized:
        details = ", ".join(
            f"{path.relative_to(output_dir).as_posix()}={size} bytes"
            for path, size in oversized
        )
        raise AssetSizeError(
            f"Generated Web Edition catalog assets exceed the {max_asset_bytes} byte limit: {details}"
        )


def write_json(path: Path, value: Any) -> None:
    path.write_text(
        json.dumps(value, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )


DEFAULT_ROW_GROUP_SIZE = 10_000
# Explicit Parquet writer <-> reader contract (Desktop parquet_wire.rs + Web DuckDB-WASM).
PARQUET_FORMAT_VERSION, PARQUET_DATA_PAGE_TYPE, PARQUET_COMPRESSION_CODEC, PARQUET_GZIP_LEVEL = 1, 0, 2, 6
PARQUET_ENCODING_PLAIN, PARQUET_LEVEL_ENCODING_RLE = 0, 3
PARQUET_PHYSICAL_TYPE_BYTE_ARRAY, PARQUET_REPETITION_REQUIRED, PARQUET_CONVERTED_TYPE_UTF8 = 6, 0, 0
PARQUET_WRITER_CONTRACT: dict[str, Any] = {
    "format_version": PARQUET_FORMAT_VERSION, "data_page_version": "1.0", "compression": "GZIP",
    "gzip_level": PARQUET_GZIP_LEVEL, "encoding": "PLAIN", "dictionary": False, "statistics": False,
    "physical_type": "BYTE_ARRAY", "repetition": "REQUIRED", "converted_type": "UTF8", "row_group_size": DEFAULT_ROW_GROUP_SIZE,
}


def write_simple_parquet(
    path: Path,
    columns: list[str],
    rows: list[dict[str, Any]],
    *,
    row_group_size: int = DEFAULT_ROW_GROUP_SIZE,
) -> None:
    """Write a minimal GZIP-compressed Parquet v1.0 file with 10k-row groups (2.1-E1)."""
    body = bytearray(b"PAR1")
    step = max(1, row_group_size)
    slices = [rows[i : i + step] for i in range(0, len(rows), step)] if rows else [[]]
    row_group_entries: list[tuple[int, list[dict[str, Any]]]] = []
    for group_rows in slices:
        column_chunks: list[dict[str, Any]] = []
        for column in columns:
            offset = len(body)
            values = b"".join(plain_byte_array(parquet_cell(row[column])) for row in group_rows)
            compressed = zlib.compress(values, level=PARQUET_GZIP_LEVEL, wbits=31)
            page_header = parquet_data_page_header(
                num_values=len(group_rows),
                uncompressed_size=len(values),
                compressed_size=len(compressed),
            )
            page = page_header + compressed
            body.extend(page)
            column_chunks.append({
                "path": [column],
                "num_values": len(group_rows),
                "data_page_offset": offset,
                "total_uncompressed_size": len(page_header) + len(values),
                "total_compressed_size": len(page),
            })
        row_group_entries.append((len(group_rows), column_chunks))

    footer = parquet_file_metadata(columns=columns, row_group_entries=row_group_entries, num_rows=len(rows))
    body.extend(footer)
    body.extend(len(footer).to_bytes(4, "little", signed=False))
    body.extend(b"PAR1")
    path.write_bytes(bytes(body))


def parquet_cell(value: Any) -> str:
    if value is None: return ""
    if isinstance(value, (list, tuple)):
        return json.dumps(list(value), ensure_ascii=False, separators=(",", ":"))
    if isinstance(value, bool): return "true" if value else "false"
    return str(value)


def plain_byte_array(value: str) -> bytes:
    data = value.encode("utf-8")
    return len(data).to_bytes(4, "little", signed=False) + data


def parquet_data_page_header(*, num_values: int, uncompressed_size: int, compressed_size: int) -> bytes:
    data_page_header = thrift_struct([
        thrift_i32_field(1, num_values), thrift_i32_field(2, PARQUET_ENCODING_PLAIN),
        thrift_i32_field(3, PARQUET_LEVEL_ENCODING_RLE), thrift_i32_field(4, PARQUET_LEVEL_ENCODING_RLE),
    ])
    return thrift_struct([
        thrift_i32_field(1, PARQUET_DATA_PAGE_TYPE), thrift_i32_field(2, uncompressed_size),
        thrift_i32_field(3, compressed_size), thrift_struct_field(5, data_page_header),
    ])


def parquet_file_metadata(
    *, columns: list[str], row_group_entries: list[tuple[int, list[dict[str, Any]]]], num_rows: int,
) -> bytes:
    schema = [
        parquet_schema_element(name="schema", num_children=len(columns)),
        *[parquet_schema_element(
            name=column, type_id=PARQUET_PHYSICAL_TYPE_BYTE_ARRAY,
            repetition_type=PARQUET_REPETITION_REQUIRED, converted_type=PARQUET_CONVERTED_TYPE_UTF8,
        ) for column in columns],
    ]
    row_groups = [
        thrift_struct([
            thrift_list_field(1, 12, [parquet_column_chunk(c) for c in chunks]),
            thrift_i64_field(2, sum(int(c["total_uncompressed_size"]) for c in chunks)),
            thrift_i64_field(3, group_num_rows),
        ])
        for group_num_rows, chunks in row_group_entries
        if chunks
    ]
    return thrift_struct([
        thrift_i32_field(1, PARQUET_FORMAT_VERSION),
        thrift_list_field(2, 12, schema),
        thrift_i64_field(3, num_rows),
        thrift_list_field(4, 12, row_groups),
        thrift_binary_field(6, "canopi generate-web-catalog"),
    ])


def parquet_schema_element(
    *,
    name: str,
    type_id: int | None = None,
    repetition_type: int | None = None,
    num_children: int | None = None,
    converted_type: int | None = None,
) -> bytes:
    fields = []
    if type_id is not None:
        fields.append(thrift_i32_field(1, type_id))
    if repetition_type is not None:
        fields.append(thrift_i32_field(3, repetition_type))
    fields.append(thrift_binary_field(4, name))
    if num_children is not None:
        fields.append(thrift_i32_field(5, num_children))
    if converted_type is not None:
        fields.append(thrift_i32_field(6, converted_type))
    return thrift_struct(fields)


def parquet_column_chunk(chunk: dict[str, Any]) -> bytes:
    return thrift_struct([
        thrift_i64_field(2, int(chunk["data_page_offset"])),
        thrift_struct_field(3, parquet_column_metadata(chunk)),
    ])


def parquet_column_metadata(chunk: dict[str, Any]) -> bytes:
    return thrift_struct([
        thrift_i32_field(1, PARQUET_PHYSICAL_TYPE_BYTE_ARRAY),
        thrift_list_field(2, 5, [PARQUET_ENCODING_PLAIN]),
        thrift_list_field(3, 8, chunk["path"]),
        thrift_i32_field(4, PARQUET_COMPRESSION_CODEC),
        thrift_i64_field(5, int(chunk["num_values"])),
        thrift_i64_field(6, int(chunk["total_uncompressed_size"])),
        thrift_i64_field(7, int(chunk["total_compressed_size"])),
        thrift_i64_field(9, int(chunk["data_page_offset"])),
    ])


THRIFT_STOP = 0
THRIFT_I32 = 5
THRIFT_I64 = 6
THRIFT_BINARY = 8
THRIFT_LIST = 9
THRIFT_STRUCT = 12


def thrift_struct(fields: list[tuple[int, int, bytes]]) -> bytes:
    output = bytearray()
    previous_field_id = 0
    for field_id, field_type, payload in fields:
        delta = field_id - previous_field_id
        if 0 < delta <= 15:
            output.append((delta << 4) | field_type)
        else:
            output.append(field_type)
            output.extend(varint(zigzag(field_id)))
        output.extend(payload)
        previous_field_id = field_id
    output.append(THRIFT_STOP)
    return bytes(output)


def thrift_i32_field(field_id: int, value: int) -> tuple[int, int, bytes]:
    return (field_id, THRIFT_I32, varint(zigzag(value)))


def thrift_i64_field(field_id: int, value: int) -> tuple[int, int, bytes]:
    return (field_id, THRIFT_I64, varint(zigzag(value)))


def thrift_binary_field(field_id: int, value: str) -> tuple[int, int, bytes]:
    data = value.encode("utf-8")
    return (field_id, THRIFT_BINARY, varint(len(data)) + data)


def thrift_struct_field(field_id: int, value: bytes) -> tuple[int, int, bytes]:
    return (field_id, THRIFT_STRUCT, value)


def thrift_list_field(field_id: int, element_type: int, values: list[Any]) -> tuple[int, int, bytes]:
    payload = bytearray()
    if len(values) < 15:
        payload.append((len(values) << 4) | element_type)
    else:
        payload.append((15 << 4) | element_type)
        payload.extend(varint(len(values)))

    for value in values:
        if element_type == THRIFT_STRUCT:
            payload.extend(value)
        elif element_type == THRIFT_BINARY:
            data = str(value).encode("utf-8")
            payload.extend(varint(len(data)))
            payload.extend(data)
        elif element_type == THRIFT_I32:
            payload.extend(varint(zigzag(int(value))))
        else:
            raise ValueError(f"Unsupported compact thrift list element type {element_type}.")
    return (field_id, THRIFT_LIST, bytes(payload))


def zigzag(value: int) -> int:
    return (value << 1) ^ (value >> 63)


def varint(value: int) -> bytes:
    output = bytearray()
    while True:
        byte = value & 0x7F
        value >>= 7
        if value:
            output.append(byte | 0x80)
        else:
            output.append(byte)
            return bytes(output)


def asset_entry(output_dir: Path, path: Path) -> artifact_contract.ArtifactAsset:
    return artifact_contract.ArtifactAsset(
        path=path.relative_to(output_dir).as_posix(),
        bytes=path.stat().st_size,
        sha256=sha256_file(path),
    )


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def shard_index(key: str, shard_count: int) -> int:
    digest = hashlib.sha256(key.encode("utf-8")).hexdigest()
    return int(digest[:8], 16) % shard_count


def table_exists(conn: sqlite3.Connection, table: str) -> bool:
    return conn.execute(
        "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?", (table,)
    ).fetchone() is not None


def table_columns(conn: sqlite3.Connection, table: str) -> set[str]:
    return {row["name"] for row in conn.execute(f"PRAGMA table_info({table})")}


def select_expr(columns: set[str], column: str) -> str:
    return column if column in columns else f"NULL AS {column}"


def first_present(*values: Any) -> str | None:
    return next((str(v) for v in values if v is not None and str(v).strip()), None)


def life_cycles_from_flags(is_annual: Any, is_biennial: Any, is_perennial: Any) -> list[str]:
    flags = ((is_annual, "Annual"), (is_biennial, "Biennial"), (is_perennial, "Perennial"))
    return [label for flag, label in flags if truthy_flag(flag)]


def truthy_flag(value: Any) -> bool:
    return value in (1, True, "1", "true", "True")


def parse_list_field(value: Any) -> list[str]:
    if value is None: return []
    if isinstance(value, (list, tuple)): return sorted_unique_strings(value)
    text = str(value).strip()
    if not text: return []
    try:
        parsed = json.loads(text)
        if isinstance(parsed, list): return sorted_unique_strings(parsed)
    except json.JSONDecodeError:
        pass
    return sorted_unique_strings(part.strip() for part in text.split(","))


def sorted_unique_strings(values: Any) -> list[str]:
    return sorted({str(value).strip() for value in values if str(value).strip()})


def main() -> int:
    parser = argparse.ArgumentParser(description="Generate reduced Web Edition catalog assets")
    parser.add_argument(
        "--export-path",
        type=Path,
        help=f"Path to canopi-data export DB (default: latest in {DEFAULT_EXPORTS_DIR})",
    )
    parser.add_argument(
        "--output-dir",
        type=Path,
        default=DEFAULT_OUTPUT_DIR,
        help=f"Output directory (default: {DEFAULT_OUTPUT_DIR})",
    )
    parser.add_argument("--species-shard-count", type=int, default=1)
    parser.add_argument("--image-shard-count", type=int, default=1)
    parser.add_argument(
        "--max-asset-bytes",
        type=int,
        default=CLOUDFLARE_PAGES_MAX_ASSET_BYTES,
        help="Maximum bytes allowed for any generated asset.",
    )
    args = parser.parse_args()

    manifest = generate_web_catalog(
        export_path=args.export_path,
        output_dir=args.output_dir,
        species_shard_count=args.species_shard_count,
        image_shard_count=args.image_shard_count,
        max_asset_bytes=args.max_asset_bytes,
    )
    asset_count = sum(
        len(manifest["assets"][key]) if isinstance(manifest["assets"][key], list) else len(manifest["assets"][key])
        for key in ["species", "names", "images"]
    )
    print(
        f"Generated Web Edition catalog manifest with {asset_count} assets at "
        f"{args.output_dir / 'manifest.json'}"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
