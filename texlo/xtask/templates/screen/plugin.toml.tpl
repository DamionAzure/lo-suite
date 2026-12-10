name     = "@@NAME@@"
version  = "0.1.0"
protocol = @@PROTOCOL@@
kind     = "screen"            # a full-screen program; `@@NAME@@ --use` hands it the whole terminal
exec     = "@@NAME@@"
package  = "texlo-@@NAME@@"    # which crate `cargo xtask install-plugins` builds
