name      = "@@NAME@@"
version   = "0.1.0"
protocol  = @@PROTOCOL@@
kind      = "service"          # a background process; `@@NAME@@ --use` opens its prompt inside Texlo
exec      = "@@NAME@@"
package   = "texlo-@@NAME@@"   # which crate `cargo xtask install-plugins` builds
restart   = "on-failure"       # never | on-failure | always
autostart = true
