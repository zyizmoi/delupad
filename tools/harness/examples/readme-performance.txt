# Type, backspace and wheel-scroll in the 1,000,000-character note (the local perf run, tools/perf/perf_run.py bench).
# Library: tools/perf/gen_library.py --md, which writes the "Perf Million" note. It is opened by name from the
# palette (an earlier version found it by a Chinese title in the old XML library, so the scene stopped
# opening it; the first bench line shows the open note's title in the screenshot "typed").
resize 1280 800
wait 4000
key cmd-k
type Perf Million
wait 600
key enter
wait 3000
click 700 248
key end
wait 300
bench 100 type x
shot typed
bench 100 key backspace
bench 100 wheel 900 500 40
shot bench-end
