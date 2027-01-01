# The benchmark and Optuna databases

No database server is running. The Cloud SQL server `spinsat-optuna` (PostgreSQL 15) was deleted on
2026-12-31: it was stopped and unused, and a stopped server still cost about $9 a month for its
address and disk (about $28 running).

## Where the data is

`gs://spinsat-results/cloud-sql-copy-2026-12-31/` (private, no expiry):

| File | Holds |
|---|---|
| `spinsat_benchmarks.sql.gz` | runs, results, competition results, instance lists |
| `optuna.sql.gz` | Optuna studies and trials |
| `postgres.sql.gz` | the default database, as good as empty |

Each was loaded into an empty database before the server was deleted, without errors, and an export of
the loaded copy had the same size as an export of the original (28.2 MB and 2.4 MB). The `check/`
folder holds those four exports. Rows were not compared one by one. Google also keeps a final backup of
the server until about 2027-01-30.

## To tune with Optuna again

`scripts/cloud_optuna.py` makes the server if it is missing. It starts **empty**, and it keeps running,
and costing, until you delete it. To have the old studies back, make the server and load the copy first:

```bash
P=spinsat; I=spinsat-optuna
gcloud sql instances create $I --project $P --database-version POSTGRES_15 --tier db-g1-small \
  --region us-central1 --storage-size 10GB --database-flags max_connections=100
SA=$(gcloud sql instances describe $I --project $P --format 'value(serviceAccountEmailAddress)')
gcloud storage buckets add-iam-policy-binding gs://spinsat-results \
  --member "serviceAccount:$SA" --role roles/storage.objectAdmin
for u in optuna benchmarks; do gcloud sql users create $u --instance $I --project $P --prompt-for-password; done
for d in optuna spinsat_benchmarks; do
  gcloud sql databases create $d --instance $I --project $P
  gcloud sql import sql $I gs://spinsat-results/cloud-sql-copy-2026-12-31/$d.sql.gz \
    --database $d --project $P
done
```

Scripts that write to it need `SPINSAT_DB_URL=postgresql://benchmarks:<password>@<address>:5432/spinsat_benchmarks`.
If a script is refused a table, the import made another user its owner: pass `--user` to the import.

Afterwards export both databases to a new dated folder (`gcloud sql export sql`), check them, and delete
the server. These commands have not been run end to end; the 2026-12-31 export, import and deletion were
done in the console.
