-- Declarations of commonly used Intel (Altera) primitives, written for
-- vhdl-fmt-lint's name resolution from Intel's public Quartus primitive documentation.
-- Ports and the parameters most often set; what is not declared here is
-- not checked. Not for simulation or synthesis: those use the vendor's own
-- library.
library ieee;
use ieee.std_logic_1164.all;

package altera_primitives_components is

  component ALT_INBUF
    generic (
      io_standard : string := "NONE";
      location : string := "NONE";
      enable_bus_hold : string := "NONE";
      weak_pull_up_resistor : string := "NONE";
      termination : string := "NONE"
    );
    port (
      i : in std_logic;
      o : out std_logic
    );
  end component;

  component ALT_INBUF_DIFF
    generic (
      io_standard : string := "NONE";
      location : string := "NONE";
      enable_bus_hold : string := "NONE";
      weak_pull_up_resistor : string := "NONE";
      termination : string := "NONE"
    );
    port (
      i : in std_logic;
      ibar : in std_logic;
      o : out std_logic
    );
  end component;

  component ALT_OUTBUF
    generic (
      io_standard : string := "NONE";
      current_strength : string := "NONE";
      slew_rate : integer := -1;
      location : string := "NONE";
      enable_bus_hold : string := "NONE";
      weak_pull_up_resistor : string := "NONE";
      termination : string := "NONE"
    );
    port (
      i : in std_logic;
      o : out std_logic
    );
  end component;

  component ALT_OUTBUF_DIFF
    generic (
      io_standard : string := "NONE";
      current_strength : string := "NONE";
      slew_rate : integer := -1;
      location : string := "NONE";
      enable_bus_hold : string := "NONE";
      weak_pull_up_resistor : string := "NONE";
      termination : string := "NONE"
    );
    port (
      i : in std_logic;
      o : out std_logic;
      obar : out std_logic
    );
  end component;

  component ALT_OUTBUF_TRI
    generic (
      io_standard : string := "NONE";
      current_strength : string := "NONE";
      slew_rate : integer := -1;
      location : string := "NONE";
      enable_bus_hold : string := "NONE";
      weak_pull_up_resistor : string := "NONE";
      termination : string := "NONE"
    );
    port (
      i : in std_logic;
      oe : in std_logic;
      o : out std_logic
    );
  end component;

  component ALT_OUTBUF_TRI_DIFF
    generic (
      io_standard : string := "NONE";
      current_strength : string := "NONE";
      slew_rate : integer := -1;
      location : string := "NONE";
      enable_bus_hold : string := "NONE";
      weak_pull_up_resistor : string := "NONE";
      termination : string := "NONE"
    );
    port (
      i : in std_logic;
      oe : in std_logic;
      o : out std_logic;
      obar : out std_logic
    );
  end component;

  component ALT_IOBUF
    generic (
      io_standard : string := "NONE";
      current_strength : string := "NONE";
      slew_rate : integer := -1;
      location : string := "NONE";
      enable_bus_hold : string := "NONE";
      weak_pull_up_resistor : string := "NONE";
      termination : string := "NONE"
    );
    port (
      i : in std_logic;
      oe : in std_logic;
      o : out std_logic;
      io : inout std_logic
    );
  end component;

  component ALT_IOBUF_DIFF
    generic (
      io_standard : string := "NONE";
      current_strength : string := "NONE";
      slew_rate : integer := -1;
      location : string := "NONE";
      enable_bus_hold : string := "NONE";
      weak_pull_up_resistor : string := "NONE";
      termination : string := "NONE"
    );
    port (
      i : in std_logic;
      oe : in std_logic;
      o : out std_logic;
      io : inout std_logic;
      iobar : inout std_logic
    );
  end component;

  component LCELL
    port (
      a_in : in std_logic;
      a_out : out std_logic
    );
  end component;

  component GLOBAL
    port (
      a_in : in std_logic;
      a_out : out std_logic
    );
  end component;

  component CARRY
    port (
      a_in : in std_logic;
      a_out : out std_logic
    );
  end component;

  component CASCADE
    port (
      a_in : in std_logic;
      a_out : out std_logic
    );
  end component;

  component OPNDRN
    port (
      a_in : in std_logic;
      a_out : out std_logic
    );
  end component;

  component TRI
    port (
      a_in : in std_logic;
      oe : in std_logic;
      a_out : out std_logic
    );
  end component;

  component DFF
    port (
      d : in std_logic;
      clk : in std_logic;
      clrn : in std_logic := '1';
      prn : in std_logic := '1';
      q : out std_logic
    );
  end component;

  component DFFE
    port (
      d : in std_logic;
      clk : in std_logic;
      ena : in std_logic := '1';
      clrn : in std_logic := '1';
      prn : in std_logic := '1';
      q : out std_logic
    );
  end component;

  component dffeas
    generic (
      power_up : string := "DONT_CARE";
      is_wysiwyg : string := "false"
    );
    port (
      d : in std_logic := '0';
      clk : in std_logic := '0';
      ena : in std_logic := '1';
      clrn : in std_logic := '1';
      prn : in std_logic := '1';
      aload : in std_logic := '0';
      asdata : in std_logic := '1';
      sclr : in std_logic := '0';
      sload : in std_logic := '0';
      devclrn : in std_logic := '1';
      devpor : in std_logic := '1';
      q : out std_logic
    );
  end component;

end package altera_primitives_components;
