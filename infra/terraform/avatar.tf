# ---------------------------------------------------------------------------
# Sean's avatar reads the VM alerts (seanbearden/avatar, docs/cloud-alerts.md)
#
# It has its own subscription, so the auto-stop function still gets every
# message. Its account can read that subscription and look up a VM's status.
# It cannot stop, start or delete anything.
# ---------------------------------------------------------------------------

resource "google_pubsub_subscription" "avatar_alerts" {
  name    = "avatar-alerts"
  project = var.project
  topic   = google_pubsub_topic.vm_alerts.id

  ack_deadline_seconds       = 60
  message_retention_duration = "604800s" # 7 days, in case the avatar is down

  expiration_policy {
    ttl = "" # never
  }
}

resource "google_pubsub_subscription_iam_member" "avatar_reads_alerts" {
  project      = var.project
  subscription = google_pubsub_subscription.avatar_alerts.name
  role         = "roles/pubsub.subscriber"
  member       = "serviceAccount:${var.avatar_service_account}"
}

resource "google_project_iam_custom_role" "avatar_vm_look" {
  project     = var.project
  role_id     = "avatarVmLook"
  title       = "Avatar: look up a VM"
  description = "Read a VM's status, using this project's API quota. Nothing else."
  permissions = [
    "compute.instances.get",
    "serviceusage.services.use",
  ]
}

resource "google_project_iam_member" "avatar_vm_look" {
  project = var.project
  role    = google_project_iam_custom_role.avatar_vm_look.id
  member  = "serviceAccount:${var.avatar_service_account}"
}
