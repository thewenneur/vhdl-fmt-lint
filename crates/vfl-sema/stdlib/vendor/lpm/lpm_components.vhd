-- Declarations of commonly used Intel (Altera) LPM (library of parameterized modules) functions, written for
-- vhdl-fmt-lint's name resolution from the public LPM specification and Intel's user guides.
-- Ports and the parameters most often set; what is not declared here is
-- not checked. Not for simulation or synthesis: those use the vendor's own
-- library.
library ieee;
use ieee.std_logic_1164.all;

package lpm_components is

  type std_logic_2d is array (natural range <>, natural range <>) of std_logic;

  component lpm_abs
    generic (
      lpm_width : natural := 1;
      lpm_hint : string := "UNUSED";
      lpm_type : string := "LPM_ABS"
    );
    port (
      data : in std_logic_vector(lpm_width - 1 downto 0);
      overflow : out std_logic;
      result : out std_logic_vector(lpm_width - 1 downto 0)
    );
  end component;

  component lpm_add_sub
    generic (
      lpm_direction : string := "UNUSED";
      lpm_pipeline : natural := 0;
      lpm_representation : string := "SIGNED";
      lpm_width : natural := 1;
      lpm_hint : string := "UNUSED";
      lpm_type : string := "LPM_ADD_SUB"
    );
    port (
      aclr : in std_logic := '0';
      add_sub : in std_logic := '1';
      cin : in std_logic := 'Z';
      clken : in std_logic := '1';
      clock : in std_logic := '0';
      cout : out std_logic;
      dataa : in std_logic_vector(lpm_width - 1 downto 0);
      datab : in std_logic_vector(lpm_width - 1 downto 0);
      overflow : out std_logic;
      result : out std_logic_vector(lpm_width - 1 downto 0)
    );
  end component;

  component lpm_bustri
    generic (
      lpm_width : natural := 1;
      lpm_hint : string := "UNUSED";
      lpm_type : string := "LPM_BUSTRI"
    );
    port (
      data : in std_logic_vector(lpm_width - 1 downto 0) := (others => '0');
      enabledt : in std_logic := '0';
      enabletr : in std_logic := '0';
      result : out std_logic_vector(lpm_width - 1 downto 0);
      tridata : inout std_logic_vector(lpm_width - 1 downto 0)
    );
  end component;

  component lpm_clshift
    generic (
      lpm_shifttype : string := "LOGICAL";
      lpm_width : natural := 1;
      lpm_widthdist : natural := 1;
      lpm_hint : string := "UNUSED";
      lpm_type : string := "LPM_CLSHIFT"
    );
    port (
      data : in std_logic_vector(lpm_width - 1 downto 0);
      direction : in std_logic := '0';
      distance : in std_logic_vector(lpm_widthdist - 1 downto 0);
      overflow : out std_logic;
      result : out std_logic_vector(lpm_width - 1 downto 0);
      underflow : out std_logic
    );
  end component;

  component lpm_compare
    generic (
      lpm_pipeline : natural := 0;
      lpm_representation : string := "UNSIGNED";
      lpm_width : natural := 1;
      lpm_hint : string := "UNUSED";
      lpm_type : string := "LPM_COMPARE"
    );
    port (
      aclr : in std_logic := '0';
      aeb : out std_logic;
      agb : out std_logic;
      ageb : out std_logic;
      alb : out std_logic;
      aleb : out std_logic;
      aneb : out std_logic;
      clken : in std_logic := '1';
      clock : in std_logic := '0';
      dataa : in std_logic_vector(lpm_width - 1 downto 0);
      datab : in std_logic_vector(lpm_width - 1 downto 0)
    );
  end component;

  component lpm_constant
    generic (
      lpm_cvalue : natural := 0;
      lpm_width : natural := 1;
      lpm_hint : string := "UNUSED";
      lpm_type : string := "LPM_CONSTANT"
    );
    port (
      result : out std_logic_vector(lpm_width - 1 downto 0)
    );
  end component;

  component lpm_counter
    generic (
      lpm_avalue : string := "UNUSED";
      lpm_direction : string := "UNUSED";
      lpm_modulus : natural := 0;
      lpm_port_updown : string := "PORT_CONNECTIVITY";
      lpm_svalue : string := "UNUSED";
      lpm_width : natural := 1;
      lpm_hint : string := "UNUSED";
      lpm_type : string := "LPM_COUNTER"
    );
    port (
      aclr : in std_logic := '0';
      aload : in std_logic := '0';
      aset : in std_logic := '0';
      cin : in std_logic := '1';
      clk_en : in std_logic := '1';
      clock : in std_logic;
      cnt_en : in std_logic := '1';
      cout : out std_logic;
      data : in std_logic_vector(lpm_width - 1 downto 0) := (others => '0');
      eq : out std_logic_vector(15 downto 0);
      q : out std_logic_vector(lpm_width - 1 downto 0);
      sclr : in std_logic := '0';
      sload : in std_logic := '0';
      sset : in std_logic := '0';
      updown : in std_logic := '1'
    );
  end component;

  component lpm_decode
    generic (
      lpm_decodes : natural := 1;
      lpm_pipeline : natural := 0;
      lpm_width : natural := 1;
      lpm_hint : string := "UNUSED";
      lpm_type : string := "LPM_DECODE"
    );
    port (
      aclr : in std_logic := '0';
      clken : in std_logic := '1';
      clock : in std_logic := '0';
      data : in std_logic_vector(lpm_width - 1 downto 0);
      enable : in std_logic := '1';
      eq : out std_logic_vector(lpm_decodes - 1 downto 0)
    );
  end component;

  component lpm_divide
    generic (
      lpm_drepresentation : string := "UNSIGNED";
      lpm_nrepresentation : string := "UNSIGNED";
      lpm_pipeline : natural := 0;
      lpm_remainderpositive : string := "TRUE";
      lpm_widthd : natural := 1;
      lpm_widthn : natural := 1;
      lpm_hint : string := "UNUSED";
      lpm_type : string := "LPM_DIVIDE"
    );
    port (
      aclr : in std_logic := '0';
      clken : in std_logic := '1';
      clock : in std_logic := '0';
      denom : in std_logic_vector(lpm_widthd - 1 downto 0);
      numer : in std_logic_vector(lpm_widthn - 1 downto 0);
      quotient : out std_logic_vector(lpm_widthn - 1 downto 0);
      remain : out std_logic_vector(lpm_widthd - 1 downto 0)
    );
  end component;

  component lpm_ff
    generic (
      lpm_avalue : string := "UNUSED";
      lpm_fftype : string := "DFF";
      lpm_svalue : string := "UNUSED";
      lpm_width : natural := 1;
      lpm_hint : string := "UNUSED";
      lpm_type : string := "LPM_FF"
    );
    port (
      aclr : in std_logic := '0';
      aload : in std_logic := '0';
      aset : in std_logic := '0';
      clock : in std_logic;
      data : in std_logic_vector(lpm_width - 1 downto 0) := (others => '1');
      enable : in std_logic := '1';
      q : out std_logic_vector(lpm_width - 1 downto 0);
      sclr : in std_logic := '0';
      sload : in std_logic := '0';
      sset : in std_logic := '0'
    );
  end component;

  component lpm_mult
    generic (
      lpm_pipeline : natural := 0;
      lpm_representation : string := "UNSIGNED";
      lpm_widtha : natural := 1;
      lpm_widthb : natural := 1;
      lpm_widthp : natural := 1;
      lpm_widths : natural := 1;
      lpm_hint : string := "UNUSED";
      lpm_type : string := "LPM_MULT"
    );
    port (
      aclr : in std_logic := '0';
      clken : in std_logic := '1';
      clock : in std_logic := '0';
      dataa : in std_logic_vector(lpm_widtha - 1 downto 0);
      datab : in std_logic_vector(lpm_widthb - 1 downto 0);
      result : out std_logic_vector(lpm_widthp - 1 downto 0);
      sum : in std_logic_vector(lpm_widths - 1 downto 0) := (others => '0')
    );
  end component;

  component lpm_mux
    generic (
      lpm_pipeline : natural := 0;
      lpm_size : natural := 2;
      lpm_width : natural := 1;
      lpm_widths : natural := 1;
      lpm_hint : string := "UNUSED";
      lpm_type : string := "LPM_MUX"
    );
    port (
      aclr : in std_logic := '0';
      clken : in std_logic := '1';
      clock : in std_logic := '0';
      data : in std_logic_2d(lpm_size - 1 downto 0, lpm_width - 1 downto 0);
      result : out std_logic_vector(lpm_width - 1 downto 0);
      sel : in std_logic_vector(lpm_widths - 1 downto 0)
    );
  end component;

  component lpm_ram_dq
    generic (
      lpm_file : string := "UNUSED";
      lpm_indata : string := "REGISTERED";
      lpm_numwords : natural := 0;
      lpm_outdata : string := "REGISTERED";
      lpm_address_control : string := "REGISTERED";
      lpm_width : natural := 1;
      lpm_widthad : natural := 1;
      lpm_hint : string := "UNUSED";
      lpm_type : string := "LPM_RAM_DQ"
    );
    port (
      address : in std_logic_vector(lpm_widthad - 1 downto 0);
      data : in std_logic_vector(lpm_width - 1 downto 0);
      inclock : in std_logic := '0';
      outclock : in std_logic := '0';
      q : out std_logic_vector(lpm_width - 1 downto 0);
      we : in std_logic
    );
  end component;

  component lpm_rom
    generic (
      lpm_address_control : string := "REGISTERED";
      lpm_file : string := "UNUSED";
      lpm_numwords : natural := 0;
      lpm_outdata : string := "REGISTERED";
      lpm_width : natural := 1;
      lpm_widthad : natural := 1;
      lpm_hint : string := "UNUSED";
      lpm_type : string := "LPM_ROM"
    );
    port (
      address : in std_logic_vector(lpm_widthad - 1 downto 0);
      inclock : in std_logic := '0';
      memenab : in std_logic := '1';
      outclock : in std_logic := '0';
      q : out std_logic_vector(lpm_width - 1 downto 0)
    );
  end component;

  component lpm_shiftreg
    generic (
      lpm_avalue : string := "UNUSED";
      lpm_direction : string := "LEFT";
      lpm_svalue : string := "UNUSED";
      lpm_width : natural := 1;
      lpm_hint : string := "UNUSED";
      lpm_type : string := "LPM_SHIFTREG"
    );
    port (
      aclr : in std_logic := '0';
      aset : in std_logic := '0';
      clock : in std_logic;
      data : in std_logic_vector(lpm_width - 1 downto 0) := (others => '0');
      enable : in std_logic := '1';
      load : in std_logic := '0';
      q : out std_logic_vector(lpm_width - 1 downto 0);
      sclr : in std_logic := '0';
      shiftin : in std_logic := '1';
      shiftout : out std_logic;
      sset : in std_logic := '0'
    );
  end component;

end package lpm_components;
