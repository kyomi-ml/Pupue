"""Make the pinned Arduino pin definitions available to the board variant."""

from os.path import join

Import("env")
framework = env.PioPlatform().get_package_dir("framework-arduino-avr")
env.Append(CPPPATH=[join(framework, "variants")])
