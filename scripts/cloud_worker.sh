#!/bin/bash
# cloud_worker.sh — Runs on the GCP VM to execute benchmarks under
# competition-faithful conditions (8-way parallel, core-pinned, turbo off).
#
# Designed to survive SSH disconnects: runs detached, writes results
# incrementally, and merges partial results on every completion.
#
# Usage: cloud_worker.sh <solver> <instances_dir> <timeout> <parallelism> <results_file> [solver_args...]

set -euo pipefail

SOLVER="$1"
INSTANCES_DIR="$2"
TIMEOUT="$3"
PARALLELISM="${4:-8}"
RESULTS_FILE="$5"
shift 5
SOLVER_ARGS=("$@")  # Extra args passed to solver (e.g., -m euler)

# GCS results URI passed via environment variable
GCS_RESULTS_URI="${GCS_RESULTS_URI:-}"

# Fixed results directory (not mktemp) so recovery can find it
RESULTS_DIR="/tmp/spinsat_results"
PROGRESS_FILE="/tmp/spinsat_progress"
STATUS_FILE="/tmp/spinsat_status"

mkdir -p "$RESULTS_DIR"
echo "0" > "$PROGRESS_FILE"
echo "running" > "$STATUS_FILE"

# --- GCS upload helper ---
upload_to_gcs() {
    # Upload merged results and per-instance files to GCS
    if [ -z "$GCS_RESULTS_URI" ]; then
        return
    fi
    gsutil -q cp "$RESULTS_FILE" "$GCS_RESULTS_URI/results.json" 2>/dev/null || true
    gsutil -q -m rsync "$RESULTS_DIR/" "$GCS_RESULTS_URI/per_instance/" 2>/dev/null || true
}

# --- Competition-faithful CPU setup ---
setup_cpu() {
    local turbo_disabled=false

    # Method 1: Intel pstate driver
    local pstate_path="/sys/devices/system/cpu/intel_pstate/no_turbo"
    if [ -f "$pstate_path" ]; then
        echo 1 > "$pstate_path" 2>/dev/null && turbo_disabled=true
    fi

    # Method 2: ACPI cpufreq / generic MSR (GCP VMs often use this)
    local boost_path="/sys/devices/system/cpu/cpufreq/boost"
    if [ -f "$boost_path" ] && [ "$turbo_disabled" = false ]; then
        echo 0 > "$boost_path" 2>/dev/null && turbo_disabled=true
    fi

    # Method 3: MSR-based disable (works on most Intel CPUs)
    if [ "$turbo_disabled" = false ] && command -v wrmsr >/dev/null 2>&1; then
        wrmsr -a 0x1a0 0x4000850089 2>/dev/null && turbo_disabled=true
    elif [ "$turbo_disabled" = false ] && [ -f /dev/cpu/0/msr ]; then
        yum install -y msr-tools 2>/dev/null || apt-get install -y msr-tools 2>/dev/null || true
        modprobe msr 2>/dev/null || true
        if command -v wrmsr >/dev/null 2>&1; then
            wrmsr -a 0x1a0 0x4000850089 2>/dev/null && turbo_disabled=true
        fi
    fi

    if [ "$turbo_disabled" = true ]; then
        echo "Turbo boost: DISABLED"
    else
        echo "Turbo boost: WARNING — could not disable (times may be optimistic)"
    fi

    local set_count=0
    for gov in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do
        [ -f "$gov" ] && echo performance > "$gov" 2>/dev/null && set_count=$((set_count + 1))
    done
    echo "CPU governor: set 'performance' on $set_count cores"
}

setup_cpu

# --- Merge function: builds results.json from per-instance files ---
# Called after every instance completion for crash-safe incremental results.
MERGE_LOCK="/tmp/spinsat_merge.lock"

merge_results() {
    local out="$1"
    # flock ensures only one worker merges at a time
    (
        flock -x 200
        {
            echo "["
            local first=true
            for f in "$RESULTS_DIR"/*.json; do
                [ -f "$f" ] || continue
                if [ "$first" = true ]; then
                    first=false
                else
                    echo ","
                fi
                cat "$f"
            done
            echo "]"
        } > "${out}.tmp"
        mv "${out}.tmp" "$out"
    ) 200>"$MERGE_LOCK"
}

# --- Build job queue ---
find "$INSTANCES_DIR" -name "*.cnf" -type f | sort > /tmp/job_queue.txt
TOTAL=$(wc -l < /tmp/job_queue.txt)
echo "Job queue: $TOTAL instances, $PARALLELISM parallel workers, timeout=${TIMEOUT}s"

# --- Worker function: runs solver on assigned instances ---
run_worker() {
    local core_id=$1
    local worker_queue=$2

    while IFS= read -r cnf_path || [ -n "$cnf_path" ]; do
        [ -z "$cnf_path" ] && continue
        local instance_name
        instance_name=$(basename "$cnf_path")
        local out_file="/tmp/solver_out_${core_id}.txt"
        local err_file="/tmp/solver_err_${core_id}.txt"

        # Run solver pinned to core
        local start_ns end_ns elapsed_ms exit_code
        start_ns=$(date +%s%N)
        set +e
        timeout "$TIMEOUT" taskset -c "$core_id" "$SOLVER" "${SOLVER_ARGS[@]}" "$cnf_path" > "$out_file" 2> "$err_file"
        exit_code=$?
        set -e
        end_ns=$(date +%s%N)
        elapsed_ms=$(( (end_ns - start_ns) / 1000000 ))

        # Parse status
        local status="UNKNOWN"
        if [ $exit_code -eq 124 ]; then
            status="TIMEOUT"
        else
            local s_line
            s_line=$(grep "^s " "$out_file" 2>/dev/null || true)
            # Whole line: "SATISFIABLE" is also part of "UNSATISFIABLE".
            if echo "$s_line" | grep -qx "s SATISFIABLE"; then
                status="SATISFIABLE"
            elif echo "$s_line" | grep -qx "s UNSATISFIABLE"; then
                status="UNSATISFIABLE"
            fi
        fi

        # Keep the answer itself, so it can be checked after the VM is gone
        cp "$out_file" "$RESULTS_DIR/${instance_name}.out"

        # Parse CNF header for vars/clauses
        local num_vars=0 num_clauses=0
        local p_line
        p_line=$(grep -m1 "^p[[:space:]]*cnf" "$cnf_path" || true)
        if [ -n "$p_line" ]; then
            num_vars=$(echo "$p_line" | awk '{print $3}')
            num_clauses=$(echo "$p_line" | awk '{print $4}')
        fi

        # Parse SpinSAT stderr
        local restarts=0 method_used="null" strategy="null" zeta="null" seed="null"
        local peak_xl_max="null" final_dt="null" solved_by="null" cdcl_handoffs=0
        local restart_strategy="null" preprocessing="null"
        if [ -f "$err_file" ]; then
            local strat_line
            strat_line=$(grep -m1 "strategy=" "$err_file" 2>/dev/null || true)
            if [ -n "$strat_line" ]; then
                strategy=$(echo "$strat_line" | sed -n 's/.*strategy=\([^,]*\),.*/\1/p')
                zeta=$(echo "$strat_line" | sed -n 's/.*zeta=\([^,]*\),.*/\1/p')
                seed=$(echo "$strat_line" | sed -n 's/.*seed=\([0-9]*\).*/\1/p')
                [ -n "$strategy" ] && strategy="\"$strategy\"" || strategy="null"
                [ -n "$zeta" ] || zeta="null"
                [ -n "$seed" ] || seed="null"
            fi
            local solved_line
            solved_line=$(grep -m1 "Solved after" "$err_file" 2>/dev/null || true)
            if [ -n "$solved_line" ]; then
                restarts=$(echo "$solved_line" | sed -n 's/.*Solved after \([0-9]*\) restarts.*/\1/p')
                method_used=$(echo "$solved_line" | sed -n 's/.*using \([^ ]*\).*/\1/p')
                [ -n "$method_used" ] && method_used="\"$method_used\"" || method_used="null"
                [ -n "$restarts" ] || restarts=0
                solved_by="\"dmm\""
            fi

            # peak_xl_max and final_dt
            local pxl
            pxl=$(grep "peak_xl_max:" "$err_file" 2>/dev/null | tail -1 | sed -n 's/.*peak_xl_max: *\([^ ]*\).*/\1/p' || true)
            [ -n "$pxl" ] && peak_xl_max="$pxl"
            local fdt
            fdt=$(grep "final_dt:" "$err_file" 2>/dev/null | tail -1 | sed -n 's/.*final_dt: *\([^ ]*\).*/\1/p' || true)
            [ -n "$fdt" ] && final_dt="$fdt"

            # CaDiCaL handoffs
            local handoff_line
            handoff_line=$(grep "UNSAT signal" "$err_file" 2>/dev/null | tail -1 || true)
            if [ -n "$handoff_line" ]; then
                cdcl_handoffs=$(echo "$handoff_line" | sed -n 's/.*handoff #\([0-9]*\).*/\1/p')
                [ -n "$cdcl_handoffs" ] || cdcl_handoffs=0
            fi

            # solved_by detection
            if grep -q "CaDiCaL found SAT\|CaDiCaL proved UNSAT\|CDCL proved UNSAT\|Adaptive CDCL proved UNSAT" "$err_file" 2>/dev/null; then
                solved_by="\"cadical\""
            fi
            if grep -q "Solved by preprocessing alone" "$err_file" 2>/dev/null; then
                solved_by="\"preprocessing\""
            fi

            # Restart strategy (from restart lines: "c Restart N Method Strategy")
            local restart_line
            restart_line=$(grep "^c Restart [0-9]" "$err_file" 2>/dev/null | tail -1 || true)
            if [ -n "$restart_line" ]; then
                local rs
                rs=$(echo "$restart_line" | awk '{print $5}')
                [ -n "$rs" ] && restart_strategy="\"$rs\""
            fi

            # Preprocessing summary
            local preproc_line
            preproc_line=$(grep -m1 "unit_prop=" "$err_file" 2>/dev/null || true)
            if [ -n "$preproc_line" ]; then
                # Extract non-zero techniques
                local techniques=""
                for tech in unit_prop pure_lit subsump self_sub bve probe; do
                    local count
                    count=$(echo "$preproc_line" | sed -n "s/.*${tech}=\([0-9]*\).*/\1/p")
                    if [ -n "$count" ] && [ "$count" -gt 0 ]; then
                        [ -n "$techniques" ] && techniques="${techniques},${tech}" || techniques="$tech"
                    fi
                done
                if [ -n "$techniques" ]; then
                    preprocessing="\"$techniques\""
                else
                    preprocessing="\"none_applied\""
                fi
            fi
        fi

        local time_s
        time_s=$(awk "BEGIN {printf \"%.4f\", $elapsed_ms / 1000.0}")
        local ratio="0"
        if [ "$num_vars" -gt 0 ]; then
            ratio=$(awk "BEGIN {printf \"%.3f\", $num_clauses / $num_vars}")
        fi

        # Write per-instance result as JSON
        cat > "$RESULTS_DIR/${instance_name}.json" <<ENDJSON
{
  "instance": "$instance_name",
  "path": "$cnf_path",
  "spinsat": {
    "status": "$status",
    "time_s": $time_s,
    "verified": "N/A",
    "num_vars": $num_vars,
    "num_clauses": $num_clauses,
    "ratio": $ratio,
    "restarts": $restarts,
    "method_used": $method_used,
    "strategy": $strategy,
    "zeta": $zeta,
    "seed": $seed,
    "peak_xl_max": $peak_xl_max,
    "final_dt": $final_dt,
    "solved_by": $solved_by,
    "cdcl_handoffs": $cdcl_handoffs,
    "restart_strategy": $restart_strategy,
    "preprocessing": $preprocessing
  }
}
ENDJSON

        # Update progress atomically
        local completed
        completed=$(cat "$PROGRESS_FILE")
        completed=$((completed + 1))
        echo "$completed" > "$PROGRESS_FILE"

        # Merge results incrementally (every instance)
        merge_results "$RESULTS_FILE"

        # Upload to GCS after each instance (non-blocking)
        upload_to_gcs &

        local short_status="???"
        case "$status" in
            SATISFIABLE)   short_status="SAT" ;;
            UNSATISFIABLE) short_status="UNSAT" ;;
            TIMEOUT)       short_status="T/O" ;;
            UNKNOWN)       short_status="UNK" ;;
        esac
        echo "[$completed/$TOTAL] core=$core_id $instance_name → $short_status ${time_s}s"

    done < "$worker_queue"
}

# --- Distribute jobs round-robin to workers ---
for i in $(seq 0 $((PARALLELISM - 1))); do
    awk "NR % $PARALLELISM == $i" /tmp/job_queue.txt > "/tmp/worker_queue_${i}.txt"
done

for i in $(seq 0 $((PARALLELISM - 1))); do
    run_worker "$i" "/tmp/worker_queue_${i}.txt" &
done

echo "All $PARALLELISM workers launched. Waiting for completion..."
wait
echo "All workers finished."

# Final merge
merge_results "$RESULTS_FILE"
# `wait` hides a worker that died, and with it the rest of its queue
DONE=$(find "$RESULTS_DIR" -name "*.json" -type f | wc -l)
if [ "$DONE" -eq "$TOTAL" ]; then
    echo "completed" > "$STATUS_FILE"
else
    echo "incomplete" > "$STATUS_FILE"
    echo "WARNING: only $DONE of $TOTAL instances have a result"
fi
echo "Results written to $RESULTS_FILE ($DONE instances)"

# Final GCS upload (blocking — ensure results are durable before exit)
if [ -n "$GCS_RESULTS_URI" ]; then
    echo "Uploading final results to $GCS_RESULTS_URI..."
    upload_to_gcs
    echo "GCS upload complete."
fi

# Cleanup temp files (keep results)
rm -f /tmp/job_queue.txt /tmp/worker_queue_*.txt "$PROGRESS_FILE"
