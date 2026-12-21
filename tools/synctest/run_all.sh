#!/bin/bash
# score every simulated shoot in /home/claude/synctest/shoots
cd /home/claude/synctest/shoots
for d in */; do d=${d%/}; f=""; [[ $d == cam* ]] && f=--no-recorder; python3 -I ../tools/eval_sync.py $d --quiet $f; done
