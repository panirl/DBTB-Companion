# Install script for directory: C:/Users/Administrator/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/keystone-engine-0.1.0/keystone/llvm/lib/Target

# Set the install prefix
if(NOT DEFINED CMAKE_INSTALL_PREFIX)
  set(CMAKE_INSTALL_PREFIX "C:/DBTBCompanionBuild/DBTB_Companion_v2.7.0/rust/target/release/build/keystone-engine/cfa87cacfa298269/out")
endif()
string(REGEX REPLACE "/$" "" CMAKE_INSTALL_PREFIX "${CMAKE_INSTALL_PREFIX}")

# Set the install configuration name.
if(NOT DEFINED CMAKE_INSTALL_CONFIG_NAME)
  if(BUILD_TYPE)
    string(REGEX REPLACE "^[^A-Za-z0-9_]+" ""
           CMAKE_INSTALL_CONFIG_NAME "${BUILD_TYPE}")
  else()
    set(CMAKE_INSTALL_CONFIG_NAME "Release")
  endif()
  message(STATUS "Install configuration: \"${CMAKE_INSTALL_CONFIG_NAME}\"")
endif()

# Set the component getting installed.
if(NOT CMAKE_INSTALL_COMPONENT)
  if(COMPONENT)
    message(STATUS "Install component: \"${COMPONENT}\"")
    set(CMAKE_INSTALL_COMPONENT "${COMPONENT}")
  else()
    set(CMAKE_INSTALL_COMPONENT)
  endif()
endif()

# Is this installation the result of a crosscompile?
if(NOT DEFINED CMAKE_CROSSCOMPILING)
  set(CMAKE_CROSSCOMPILING "FALSE")
endif()

if(NOT CMAKE_INSTALL_LOCAL_ONLY)
  # Include the install script for each subdirectory.
  include("C:/DBTBCompanionBuild/DBTB_Companion_v2.7.0/rust/target/release/build/keystone-engine/cfa87cacfa298269/out/build/llvm/lib/Target/AArch64/cmake_install.cmake")
  include("C:/DBTBCompanionBuild/DBTB_Companion_v2.7.0/rust/target/release/build/keystone-engine/cfa87cacfa298269/out/build/llvm/lib/Target/ARM/cmake_install.cmake")
  include("C:/DBTBCompanionBuild/DBTB_Companion_v2.7.0/rust/target/release/build/keystone-engine/cfa87cacfa298269/out/build/llvm/lib/Target/Hexagon/cmake_install.cmake")
  include("C:/DBTBCompanionBuild/DBTB_Companion_v2.7.0/rust/target/release/build/keystone-engine/cfa87cacfa298269/out/build/llvm/lib/Target/Mips/cmake_install.cmake")
  include("C:/DBTBCompanionBuild/DBTB_Companion_v2.7.0/rust/target/release/build/keystone-engine/cfa87cacfa298269/out/build/llvm/lib/Target/PowerPC/cmake_install.cmake")
  include("C:/DBTBCompanionBuild/DBTB_Companion_v2.7.0/rust/target/release/build/keystone-engine/cfa87cacfa298269/out/build/llvm/lib/Target/Sparc/cmake_install.cmake")
  include("C:/DBTBCompanionBuild/DBTB_Companion_v2.7.0/rust/target/release/build/keystone-engine/cfa87cacfa298269/out/build/llvm/lib/Target/SystemZ/cmake_install.cmake")
  include("C:/DBTBCompanionBuild/DBTB_Companion_v2.7.0/rust/target/release/build/keystone-engine/cfa87cacfa298269/out/build/llvm/lib/Target/X86/cmake_install.cmake")

endif()

string(REPLACE ";" "\n" CMAKE_INSTALL_MANIFEST_CONTENT
       "${CMAKE_INSTALL_MANIFEST_FILES}")
if(CMAKE_INSTALL_LOCAL_ONLY)
  file(WRITE "C:/DBTBCompanionBuild/DBTB_Companion_v2.7.0/rust/target/release/build/keystone-engine/cfa87cacfa298269/out/build/llvm/lib/Target/install_local_manifest.txt"
     "${CMAKE_INSTALL_MANIFEST_CONTENT}")
endif()
